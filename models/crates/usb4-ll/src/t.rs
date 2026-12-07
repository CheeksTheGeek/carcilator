// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing parameters of the USB4 Logical Layer in picoseconds (USB4 Table 4-73 "Logical Layer Timing Parameters", Table 3-33 LFPS, Table 3-32 sideband
//! channel). Every constant names its source; `min` / `max` are the table columns. The Re-timer Specification constants are in `retimer`.

pub const NS: u64 = 1_000;
pub const US: u64 = 1_000_000;
pub const MS: u64 = 1_000_000_000;
pub const SEC: u64 = 1_000_000_000_000;

// ---- sideband (USB4 3.3, Table 3-32; 4.6 Table 4-73) ------------------------------------------------------------------------------------------------
/// SBX_UI 970 ns .. 1030 ns (Table 3-32 note 8); nominal 1 Mb/s.
pub const SB_UI_MIN: u64 = 970 * NS;
pub const SB_UI_NOM: u64 = 1000 * NS;
pub const SB_UI_MAX: u64 = 1030 * NS;
/// tSBInterSymbolGap: the time between the stop bit of a Symbol and the start bit of the next Symbol of the same Transaction, max 1 ms.
pub const T_SB_INTER_SYMBOL_GAP_MAX: u64 = 1 * MS;
pub const T_DISCONNECT_TX_MIN: u64 = 50 * MS;
pub const T_DISCONNECT_RX_MIN: u64 = 14 * US;
pub const T_DISCONNECT_RX_MAX: u64 = 1000 * US;
pub const T_CONNECT_RX_MIN: u64 = 25 * US;
pub const T_CMD_RESPONSE_MAX: u64 = 50 * MS;
pub const T_AT_TIMEOUT_MIN: u64 = 100 * MS;
pub const T_RT_TIMEOUT_MIN: u64 = 100 * MS;
pub const T_LT_PHASE4_MIN: u64 = 25 * MS;
pub const T_LANE_PARAMS_LANEINIT_MIN: u64 = 1 * MS;
pub const T_LANE_PARAMS_MAX: u64 = 5 * MS;
pub const T_TXFFE_RESPONSE_MAX: u64 = 2 * MS;
pub const T_POLL_TXFFE_MIN: u64 = 1 * MS;
pub const T_POLL_TXFFE_MAX: u64 = 5 * MS;
pub const T_WAKE_BITS_MIN: u64 = 1;
pub const T_WAKE_BITS_MAX: u64 = 9;
pub const T_DISABLED_MIN: u64 = 10 * MS;
pub const T_SET_SR_MAX: u64 = 50 * MS;
pub const T_LOCAL_SB_ACCESS_MAX: u64 = 50 * MS;
pub const T_REMOTE_SB_ACCESS_MAX: u64 = 150 * MS;
pub const T_SWITCH_ACK_MIN: u64 = 1 * MS;
pub const T_SWITCH_ACK_MAX: u64 = 10 * MS;
pub const T_ACTIVATE_NEW_TX_MIN: u64 = 1 * MS;

// ---- training / lane adapter (Table 4-73) -----------------------------------------------------------------------------------------------------------
pub const T_TRAINING_ERROR_MIN: u64 = 480 * US;
pub const T_TRAINING_ERROR_MAX: u64 = 700 * US;
pub const T_TRAINING_ABORT1_MIN: u64 = 1 * SEC;
pub const T_TRAINING_ABORT2_MIN: u64 = 100 * MS;
pub const T_GEN4_TS1_MAX: u64 = 400 * MS;
pub const T_GEN4_TS2_MAX: u64 = 200 * MS;
pub const T_BONDING_MIN: u64 = 40 * US;
pub const T_BONDING_MAX: u64 = 100 * US;
pub const T_RX_LOCK_MAX_G23: u64 = 50 * US;
pub const T_RX_LOCK_MAX_G4: u64 = 30 * US;
pub const T_TRAINING_TRANSITION_MAX_HOST: u64 = 7 * US;
pub const T_TRAINING_TRANSITION_MAX_DEVICE: u64 = 1 * US;
pub const T_ACTIVATE_SSC_MAX_FROM_CLD: u64 = 1000 * US;
pub const T_ACTIVATE_SSC_MAX: u64 = 10 * US;
pub const T_SSC_ACTIVATED_MIN: u64 = 2 * US;
pub const T_SSC_ACTIVATED_MAX_FROM_CLD: u64 = 1000 * US;
pub const T_SSC_ACTIVATED_MAX: u64 = 5 * US;
pub const T_TX_SLOS_MIN_G2: u64 = 200 * NS;
pub const T_TX_SLOS_MIN_G3: u64 = 100 * NS;
pub const T_TS2_TIMEOUT_MIN: u64 = 9 * US;
pub const T_GEN4_TS2_LOCK_MAX: u64 = 30 * US;
pub const T_SYMBOL_LOCK_MAX: u64 = 1 * US;

// ---- low power (Table 4-73) --------------------------------------------------------------------------------------------------------------------------------
pub const T_CLX_IDLE_RX_MIN: u64 = 130 * NS;
pub const T_CLX_RETRY_MIN: u64 = 1500 * NS;
/// A Port that rejects a crossing request decides that the partner's request has ended after this long without one (defined here: more than four RS-FEC blocks; the specification says
/// "for as long as it receives" the request).
pub const T_CLX_CROSS_QUIET: u64 = 700 * NS;
pub const T_CLX_REQUEST_MAX_HOST: u64 = 14 * US;
pub const T_CLX_REQUEST_MAX_DEVICE: u64 = 2 * US;
pub const T_CLX_RESPONSE_MAX: u64 = 800 * NS;
pub const T_CLX_SETUP_MAX: u64 = 200 * US;
pub const T_CLX_ACCEPT_MIN: u64 = 500 * US;
pub const T_TX_OFF_MAX_G23: u64 = 100 * NS;
pub const T_TX_OFF_MAX_G4: u64 = 150 * NS;
pub const T_ENTER_LFPS1_MIN_G23: u64 = 400 * NS;
pub const T_ENTER_LFPS1_MAX_G23: u64 = 500 * NS;
pub const T_ENTER_LFPS2_MIN_G23: u64 = 2500 * NS;
pub const T_ENTER_LFPS2_MAX_G23: u64 = 5000 * NS;
pub const T_ENTER_LFPS2_MIN_G4: u64 = 400 * NS;
pub const T_ENTER_LFPS2_MAX_G4: u64 = 500 * NS;
/// tEnterLFPS3 "18 .. 25" (unit lost in the text dump; read as microseconds from the rendered Table 4-73 and consistent with the use "time between
/// shutting down the transmitter to the last LFPS sent on CL1/2 exit flow", Gen 4 only).
pub const T_ENTER_LFPS3_MIN: u64 = 18 * US;
pub const T_ENTER_LFPS3_MAX: u64 = 25 * US;
pub const T_ENTER_LFPS4_MIN: u64 = 1700 * NS;
pub const T_ENTER_LFPS4_MAX: u64 = 2000 * NS;
pub const T_ENTER_LFPS5_MIN: u64 = 2500 * NS;
pub const T_ENTER_LFPS5_MAX: u64 = 3000 * NS;
pub const T_TIME_IN_CL0_MIN: u64 = 500 * NS;
pub const T_LFPS_DURATION_MAX: u64 = 2560 * NS;
pub const T_STOP_LFPS1_MAX: u64 = 150 * US;
pub const T_STOP_LFPS2_MAX: u64 = 2 * US;
pub const T_CL0S_SWITCH_MIN: u64 = 500 * US;
pub const T_WARMUP_CL0S_MAX: u64 = 50 * US;
pub const T_WARMUP_CL1_MAX: u64 = 21 * US;
pub const T_WARMUP_CL2_MAX: u64 = 250 * US;
pub const T_WAKE_RESPONSE_MAX_HOST: u64 = 7 * US;
pub const T_WAKE_RESPONSE_MAX_DEVICE: u64 = 1 * US;

// ---- recovery (Table 4-73) --------------------------------------------------------------------------------------------------------------------------------
pub const T_RECOVERY_ABORT_MAX: u64 = 10 * MS;
pub const T_RECOVERY_RESPONSE_MAX: u64 = 200 * US;
pub const T_RECOVERY_TX_OFF_MAX: u64 = 150 * US;
pub const T_RECOVERY_RX_OFF_MAX: u64 = 50 * US;
pub const T_RECOVERY_RX_ERR_MAX: u64 = 150 * US;
/// tRecoveryTLPause = PENDING_HP_TIMER (USB3 Gen X) - 7 us (Equation 4-12), PENDING_HP_TIMER minimum 20 us (Table 9-7): 13 us.
pub const T_RECOVERY_TL_PAUSE_MAX: u64 = 20 * US - 7 * US;

// ---- LFPS (USB4 3.4.1, Table 3-33) -------------------------------------------------------------------------------------------------------------------------
pub const LFPS_T_PERIOD_MIN: u64 = 20 * NS;
pub const LFPS_T_PERIOD_MAX: u64 = 80 * NS;
pub const T_PRE_DATA_MIN: u64 = 80 * NS;
pub const T_PRE_DATA_MAX: u64 = 120 * NS;
/// LFPS_DUTY_CYCLE 45 .. 55 %.
pub const LFPS_DUTY_MIN_PCT: u64 = 45;
pub const LFPS_DUTY_MAX_PCT: u64 = 55;
/// LFPS cycles sent by an exit initiator: at least 16 (Gen 2/3 CL0s exit, Gen 4 CL1/2 exit after detecting), at least 5 on a response (4.2.1.6.5.2).
pub const LFPS_MIN_CYCLES_INIT: u32 = 16;
pub const LFPS_MIN_CYCLES_RESPONSE: u32 = 5;
pub const LFPS_DETECT_CYCLES: u32 = 2;

// ---- line time of one lane interface unit (README section 1) ----------------------------------------------------------------------------------
pub const TICK_G23_PS: u64 = 6600;
pub const TICK_G4_PS: u64 = 1094;

// ---- lane skew, training timers of this model -----------------------------------------------------------------------------------------------------
/// LANE_TO_LANE_SKEW of the enabled transmitters of one Port at TP2: 26 ns (USB4 Table 3-2 Gen 2 / Gen 3, Table 3-22 Gen 4, CTS 4.020 step 8; informative budget of
/// Table 3-2 note 5: Router IC TX pins 8 ns, each Re-timer 8 ns, media 2 ns).
pub const LANE_TO_LANE_SKEW_TX_MAX: u64 = 26 * NS;
/// Lane-to-lane skew a receiver tolerates without a De-skew Buffer Error: 44 ns (USB4 Table 3-9 Gen 2 / Gen 3, Table 3-26 Gen 4, CTS 4.043).
pub const LANE_TO_LANE_SKEW_RX_MAX: u64 = 44 * NS;
/// Additional skew a Re-timer transmitter may add between Lane 0 and Lane 1 (Re-Timer Table 4-6, tSkew).
pub const T_SKEW_RT_MAX: u64 = 8 * NS;
/// Value of tTrainingError this Port implements (defined here: any value of 480 us .. 700 us is allowed, Table 4-73; 490 us is below the 500 us the CTS waits, TD 4.042 step 10).
pub const T_TRAINING_ERROR_IMPL: u64 = 490 * US;
