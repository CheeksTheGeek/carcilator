//! The prefix stack shared by the writers (`m_prefixStack`, verilated_vcd_c.cpp:323).

use crate::types::{PrefixType, last_word};

pub struct PrefixStack {
    stack: Vec<(String, PrefixType)>,
}

impl Default for PrefixStack {
    fn default() -> Self {
        // The constructor makes an empty entry
        PrefixStack {
            stack: vec![(String::new(), PrefixType::ScopeModule)],
        }
    }
}

impl PrefixStack {
    pub fn prefix(&self) -> &str {
        &self.stack.last().expect("prefix stack never empty").0
    }

    /// `pushPrefix`.  `proper` says whether `ty` opens a real scope in the format.
    /// Returns `lastWord(newPrefix)` unless the push was one of the `$rootio` shortcuts
    /// (which open nothing); the caller decides from `ty` whether a scope opens.
    pub fn push(&mut self, name: &str, ty: PrefixType, proper: bool) -> Option<String> {
        // An empty name means this is the root of a model created with name()=="".
        // The tools get upset if we try to pass this as empty, so signals go under a
        // new $rootio scope, but they are peers rather than children.
        let prev = self.prefix().to_string();
        if (name == "$rootio" && !prev.is_empty()) || name.is_empty() {
            // Upper has name, we can suppress inserting $rootio, but still push so pop works
            self.stack.push((prev, PrefixType::RootioWrapper));
            return None;
        }
        let new_prefix = format!("{prev}{name}");
        let scope = last_word(&new_prefix).to_string();
        self.stack.push((
            if proper {
                format!("{new_prefix} ")
            } else {
                new_prefix
            },
            ty,
        ));
        Some(scope)
    }

    /// `popPrefix`; returns the type that was popped.
    pub fn pop(&mut self) -> PrefixType {
        assert!(self.stack.len() > 1, "popPrefix underflow");
        self.stack.pop().expect("non-empty").1
    }
}
