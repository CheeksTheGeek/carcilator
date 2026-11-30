// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `SceMiMessageData` (5.4.5, 5.5.5), `SceMiEC` (5.4.2.1) and `SceMiIC` (5.4.2.2).

use crate::rules::{MacroRule, Violations};
use std::sync::{Arc, Mutex};

/// Where an API object reports the violations it detects (the infrastructure's list).
pub type Sink = Arc<Mutex<Violations>>;

/// `SceMiErrorType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceMiErrorType {
    Ok,
    Error,
}

/// `SceMiEC`: the error structure of every API call. `rule` is the checker rule the error belongs to (the same ID is recorded as
/// a violation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceMiEc {
    pub culprit: String,
    pub message: String,
    pub kind: SceMiErrorType,
    pub id: i32,
    pub rule: Option<MacroRule>,
}

impl SceMiEc {
    pub fn ok() -> SceMiEc {
        SceMiEc { culprit: String::new(), message: String::new(), kind: SceMiErrorType::Ok, id: 0, rule: None }
    }
    pub fn new(rule: MacroRule, culprit: &str, message: String) -> SceMiEc {
        SceMiEc { culprit: culprit.into(), message, kind: SceMiErrorType::Error, id: rule as i32 + 1, rule: Some(rule) }
    }
}

impl std::fmt::Display for SceMiEc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.culprit, self.message)
    }
}

/// `SceMiIC` type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceMiInfoType {
    Info,
    Warning,
}

/// `SceMiIC`: an informational status or warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceMiIc {
    pub culprit: String,
    pub message: String,
    pub kind: SceMiInfoType,
    pub id: i32,
}

/// Record `ec` as a violation in `sink` (if any) and return it.
#[track_caller]
pub(crate) fn fail(sink: &Option<Sink>, t_ps: u64, who: &str, rule: MacroRule, culprit: &str, msg: String) -> SceMiEc {
    if let Some(s) = sink {
        s.lock().unwrap_or_else(|e| e.into_inner()).push(rule, t_ps, who, msg.clone());
    }
    SceMiEc::new(rule, culprit, msg)
}

/// `SceMiMessageData`: a message of a fixed width, in 32 bit words (word 0 holds bits 31..0), with the cycle stamp of an output
/// message (5.4.5.2).
#[derive(Clone, Debug)]
pub struct MessageData {
    width: u32,
    words: Vec<u32>,
    stamp: u64,
    sink: Option<Sink>,
    /// Handed to a receive callback (it must not be sent, 5.4.7.1).
    rx: bool,
    /// Port the object was made for (`SceMiMessageDataNew(inPortProxy)`), empty for a free standing object.
    port: String,
}

impl PartialEq for MessageData {
    fn eq(&self, o: &MessageData) -> bool {
        self.width == o.width && self.words == o.words
    }
}

impl MessageData {
    /// A zeroed message of `width` bits (`SceMiMessageData(const SceMiMessageInPortProxy &)` for the port of that width).
    pub fn new(width: u32) -> MessageData {
        MessageData { width, words: vec![0; width.div_ceil(32) as usize], stamp: 0, sink: None, rx: false, port: String::new() }
    }
    pub(crate) fn for_port(width: u32, port: &str, sink: Sink) -> MessageData {
        let mut m = MessageData::new(width);
        m.port = port.into();
        m.sink = Some(sink);
        m
    }
    pub(crate) fn from_words(width: u32, words: &[u32], stamp: u64) -> MessageData {
        let mut m = MessageData::new(width);
        for (i, w) in words.iter().take(m.words.len()).enumerate() {
            m.words[i] = *w;
        }
        m.mask_top();
        m.stamp = stamp;
        m.rx = true;
        m
    }
    /// Is this the message object of a receive callback?
    pub fn is_receive_object(&self) -> bool {
        self.rx
    }
    fn mask_top(&mut self) {
        let r = self.width % 32;
        if r != 0
            && let Some(last) = self.words.last_mut()
        {
            *last &= (1u32 << r) - 1;
        }
    }
    pub fn width_in_bits(&self) -> u32 {
        self.width
    }
    pub fn width_in_words(&self) -> u32 {
        self.width.div_ceil(32)
    }
    /// The cycle stamp of a received message (5.4.5.2): the number of 1/1 controlled clock cycles since the end of Creset.
    pub fn cycle_stamp(&self) -> u64 {
        self.stamp
    }
    /// The words, little endian word order.
    pub fn words(&self) -> &[u32] {
        &self.words
    }
    #[track_caller]
    fn index_err(&self, what: &str, msg: String) -> SceMiEc {
        fail(&self.sink, 0, &self.port, MacroRule::MsgIndex, what, msg) // wrapper: the site is the caller of `index_err`
    }
    /// `Set(i, word)`.
    pub fn set(&mut self, i: u32, word: u32) -> Result<(), SceMiEc> {
        if crate::mutation::off("msg_set_word", i64::from(i)) >= i64::from(self.width_in_words()) {
            return Err(self.index_err("SceMiMessageData::Set", format!("word index {i} outside {} words", self.width_in_words())));
        }
        self.words[i as usize] = word;
        self.mask_top();
        Ok(())
    }
    /// `SetBit(i, bit)`.
    pub fn set_bit(&mut self, i: u32, bit: bool) -> Result<(), SceMiEc> {
        if crate::mutation::off("msg_set_bit", i64::from(i)) >= i64::from(self.width) {
            return Err(self.index_err("SceMiMessageData::SetBit", format!("bit index {i} outside {} bits", self.width)));
        }
        let (w, b) = ((i / 32) as usize, i % 32);
        if bit {
            self.words[w] |= 1 << b;
        } else {
            self.words[w] &= !(1 << b);
        }
        Ok(())
    }
    /// `SetBitRange(i, range, bits)`: `range` bits starting at bit `i` (1 to 32); the lowest bit of `bits` goes to bit `i`.
    pub fn set_bit_range(&mut self, i: u32, range: u32, bits: u32) -> Result<(), SceMiEc> {
        if range == 0 || crate::mutation::off("msg_range_set", i64::from(range)) > 32 || i64::from(i.saturating_add(range)) > crate::mutation::off("msg_range_end_set", i64::from(self.width)) {
            return Err(self.index_err("SceMiMessageData::SetBitRange", format!("bits {i}+{range} outside {} bits (range 1..=32)", self.width)));
        }
        for k in 0..range {
            self.set_bit(i + k, (bits >> k) & 1 == 1)?;
        }
        Ok(())
    }
    /// `Get(i)`.
    pub fn get(&self, i: u32) -> Result<u32, SceMiEc> {
        self.words
            .get(i as usize)
            .copied()
            .ok_or_else(|| self.index_err("SceMiMessageData::Get", format!("word index {i} outside {} words", self.width_in_words())))
    }
    /// `GetBit(i)`.
    pub fn get_bit(&self, i: u32) -> Result<bool, SceMiEc> {
        if crate::mutation::off("msg_get_bit", i64::from(i)) >= i64::from(self.width) {
            return Err(self.index_err("SceMiMessageData::GetBit", format!("bit index {i} outside {} bits", self.width)));
        }
        Ok((self.words[(i / 32) as usize] >> (i % 32)) & 1 == 1)
    }
    /// `GetBitRange(i, range)`.
    pub fn get_bit_range(&self, i: u32, range: u32) -> Result<u32, SceMiEc> {
        if range == 0 || range > 32 || i.saturating_add(range) > self.width {
            return Err(self.index_err("SceMiMessageData::GetBitRange", format!("bits {i}+{range} outside {} bits (range 1..=32)", self.width)));
        }
        let mut v = 0u32;
        for k in 0..range {
            if self.get_bit(i + k)? {
                v |= 1 << k;
            }
        }
        Ok(v)
    }
}
