//! A simulated YubiKey for tests: the device side of the OTP HID challenge-response
//! protocol over [`FeatureReports`]. Parses frames, checks sequence numbers and CRC,
//! computes HMAC-SHA1 with the slot secret, can require a touch, stay silent, corrupt its
//! CRC, send short or misnumbered responses. Test support only (feature `simulator`).

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::expect_used)]

use crate::HwKeyError;
use crate::otp_hid::*;
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq)]
pub enum Touch {
    None,
    /// This many polls report "waiting for touch", then the response is ready.
    Polls(usize),
    Forever,
}

#[derive(Default)]
struct State {
    frame: Vec<u8>,
    last_seq: Option<usize>,
    response: Option<Vec<u8>>,
    next_chunk: usize,
    touch_left: usize,
    touch_forever: bool,
    busy_left: usize,
    written: Vec<[u8; 8]>,
    resets: usize,
    violations: usize,
    frames_ok: usize,
}

pub struct Sim {
    pub secrets: [Vec<u8>; 2],
    pub touch: Touch,
    pub corrupt_crc: bool,
    pub silent: bool,
    pub truncate_reports: Option<usize>,
    pub wrong_seq: bool,
    pub busy_polls: usize,
    state: Mutex<State>,
}

impl Sim {
    pub fn raw() -> Sim {
        Sim {
            secrets: [b"slot-one-secret-0123".to_vec(), b"slot-two-secret-4567".to_vec()],
            touch: Touch::None,
            corrupt_crc: false,
            silent: false,
            truncate_reports: None,
            wrong_seq: false,
            busy_polls: 1,
            state: Mutex::new(State::default()),
        }
    }
    pub fn arc(self) -> Arc<Sim> {
        Arc::new(self)
    }
    pub fn written(&self) -> Vec<[u8; 8]> {
        self.state.lock().unwrap().written.clone()
    }
    pub fn violations(&self) -> usize {
        self.state.lock().unwrap().violations
    }
    pub fn resets(&self) -> usize {
        self.state.lock().unwrap().resets
    }
    pub fn frames_ok(&self) -> usize {
        self.state.lock().unwrap().frames_ok
    }
}

impl FeatureReports for Arc<Sim> {
    fn set_feature(&self, r: &[u8; 8]) -> Result<(), HwKeyError> {
        let mut st = self.state.lock().unwrap();
        st.written.push(*r);
        if r[7] == DUMMY_REPORT_WRITE {
            st.resets += 1;
            st.response = None;
            st.next_chunk = 0;
            st.frame.clear();
            st.last_seq = None;
            st.touch_left = 0;
            st.touch_forever = false;
            return Ok(());
        }
        if st.busy_left > 0 {
            st.violations += 1; // written while the device said "busy"
        }
        assert!(r[7] & SLOT_WRITE_FLAG != 0);
        let seq = (r[7] & SEQUENCE_MASK) as usize;
        if seq == 0 {
            st.frame = vec![0; FRAME_LEN];
            st.last_seq = None;
        } else if st.last_seq.is_none_or(|l| seq <= l) || st.frame.is_empty() {
            st.violations += 1;
            return Ok(());
        }
        st.last_seq = Some(seq);
        st.frame[seq * 7..seq * 7 + 7].copy_from_slice(&r[..7]);
        st.busy_left = self.busy_polls;
        if seq == REPORTS_PER_FRAME - 1 {
            let frame = std::mem::take(&mut st.frame);
            let payload = &frame[..64];
            let crc = u16::from_le_bytes([frame[65], frame[66]]);
            if crc != crc16(payload) || self.silent {
                st.violations += 100;
                return Ok(());
            }
            let idx = match frame[64] {
                CMD_CHAL_HMAC1 => 0,
                CMD_CHAL_HMAC2 => 1,
                _ => {
                    st.violations += 100;
                    return Ok(());
                }
            };
            let pad = payload[63];
            let mut end = 64;
            while end > 1 && payload[end - 1] == pad {
                end -= 1;
            }
            let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(&self.secrets[idx]).unwrap();
            mac.update(&payload[..end]);
            let mut resp = mac.finalize().into_bytes().to_vec();
            let mut c = !crc16(&resp);
            if self.corrupt_crc {
                c ^= 0x0101;
            }
            resp.extend_from_slice(&c.to_le_bytes());
            resp.resize(28, 0);
            st.response = Some(resp);
            st.next_chunk = 0;
            st.frames_ok += 1;
            match self.touch {
                Touch::None => {}
                Touch::Polls(n) => st.touch_left = n,
                Touch::Forever => st.touch_forever = true,
            }
        }
        Ok(())
    }

    fn get_feature(&self) -> Result<[u8; 8], HwKeyError> {
        let mut st = self.state.lock().unwrap();
        if st.busy_left > 0 {
            st.busy_left -= 1;
            return Ok([0, 0, 0, 0, 0, 0, 0, SLOT_WRITE_FLAG]);
        }
        if st.touch_forever {
            return Ok([0, 0, 0, 0, 0, 0, 0, RESP_TIMEOUT_WAIT_FLAG | 7]);
        }
        if st.touch_left > 0 {
            st.touch_left -= 1;
            return Ok([0, 0, 0, 0, 0, 0, 0, RESP_TIMEOUT_WAIT_FLAG | 7]);
        }
        let limit = self.truncate_reports.unwrap_or(4);
        if let Some(resp) = st.response.clone() {
            let i = st.next_chunk;
            if i < limit {
                st.next_chunk += 1;
                let mut r = [0u8; 8];
                r[..7].copy_from_slice(&resp[i * 7..i * 7 + 7]);
                let seq = if self.wrong_seq && i == 1 { 5 } else { i as u8 };
                r[7] = RESP_PENDING_FLAG | seq;
                return Ok(r);
            }
        }
        Ok([0; 8])
    }
}
