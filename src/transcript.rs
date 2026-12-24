use std::slice;
use std::str;

/// See mac/WorkbenchCore.h. Keep fractions across deltas, but round each
/// completed message separately, as the usage badge does.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TokenEstimate {
    pub total: u64,
    pub last_quarters: u64,
}

fn rounded(quarters: u64) -> u64 {
    quarters / 4 + u64::from(quarters % 4 >= 2)
}

fn scalar_quarters(ch: char) -> u64 {
    // Match Foundation's whitespacesAndNewlines, including zero-width space.
    if ch.is_whitespace() || ch == '\u{200b}' {
        0
    } else if ch.is_ascii() {
        1
    } else {
        4
    }
}

impl TokenEstimate {
    pub fn update(self, text: &str, continuation: bool) -> Self {
        let previous = if continuation { self.last_quarters } else { 0 };
        let last_quarters = text
            .chars()
            .map(scalar_quarters)
            .fold(previous, u64::saturating_add);
        Self {
            total: self
                .total
                .saturating_sub(rounded(previous))
                .saturating_add(rounded(last_quarters)),
            last_quarters,
        }
    }
}

/// Streaming PTY counter. Keep only incomplete UTF-8 and the ANSI parser state
/// between reads. The raw terminal bytes are still passed unchanged to xterm.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct TerminalEstimate {
    pub quarters: u64,
    escape: u8,
    pending_len: u8,
    pending: [u8; 3],
}

impl TerminalEstimate {
    fn consume(&mut self, ch: char) {
        // CSI = ESC [ parameters intermediates final. A malformed sequence
        // must not hide the rest of the output.
        self.escape = match (self.escape, ch) {
            (_, '\x1b') => 1,
            (1, '[') | (_, '\u{9b}') => 2,
            (2, '0'..='?') => 2,
            (2 | 3, ' '..='/') => 3,
            (2 | 3, '@'..='~') => 0,
            _ => {
                if !ch.is_control() {
                    self.quarters = self.quarters.saturating_add(scalar_quarters(ch));
                }
                0
            }
        };
    }

    pub fn update(&mut self, bytes: &[u8]) {
        // Only a split scalar requires joining the pending bytes to this read.
        let joined;
        let mut input = bytes;
        if (1..=3).contains(&self.pending_len) {
            joined = [&self.pending[..usize::from(self.pending_len)], bytes].concat();
            input = &joined;
        }
        self.pending_len = 0;
        let mut chunks = input.utf8_chunks().peekable();
        while let Some(chunk) = chunks.next() {
            for ch in chunk.valid().chars() {
                self.consume(ch);
            }
            let tail = chunk.invalid();
            if tail.is_empty() {
                continue;
            }
            if chunks.peek().is_none()
                && matches!(str::from_utf8(tail), Err(error) if error.error_len().is_none())
            {
                self.pending[..tail.len()].copy_from_slice(tail);
                self.pending_len = tail.len() as u8;
            } else {
                self.consume(char::REPLACEMENT_CHARACTER);
            }
        }
    }
}

/// Advance the counter for one PTY read. No pointer is retained.
///
/// # Safety
/// A non-null buffer must be readable and immutable for `len` bytes during the call.
#[no_mangle]
pub unsafe extern "C" fn nw_terminal_estimate(
    mut estimate: TerminalEstimate,
    data: *const u8,
    len: usize,
) -> TerminalEstimate {
    if !data.is_null() && len <= 32_768 {
        // SAFETY: the caller lends one bounded PTY buffer for this call only.
        estimate.update(unsafe { slice::from_raw_parts(data, len) });
    }
    estimate
}

/// Append a UTF-8 message or continue the last message. Invalid input leaves
/// the estimate unchanged. No pointer is retained or returned.
///
/// # Safety
/// For nonzero `len`, a non-null `data` must point to a single readable
/// allocation of at least `len` bytes, immutable for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn nw_token_estimate(
    estimate: TokenEstimate,
    data: *const u8,
    len: usize,
    continuation: bool,
) -> TokenEstimate {
    if len == 0 {
        return estimate.update("", continuation);
    }
    if data.is_null() || len > isize::MAX as usize {
        return estimate;
    }
    // SAFETY: the caller lends one contiguous buffer for this call only.
    let bytes = unsafe { slice::from_raw_parts(data, len) };
    match str::from_utf8(bytes) {
        Ok(text) => estimate.update(text, continuation),
        Err(_) => estimate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_scalars_and_ignores_foundation_whitespace() {
        let state =
            TokenEstimate::default().update("a\0\t \r\n\u{200b}\u{3000}中🦀e\u{301}", false);
        assert_eq!(state.last_quarters, 15);
        assert_eq!(state.total, 4);
    }

    #[test]
    fn rounds_messages_individually_and_deltas_only_once() {
        let state = TokenEstimate::default().update("ab", false);
        assert_eq!(state.update("cd", false).total, 2);
        let streamed = state.update("cd", true).update("e", true);
        assert_eq!(streamed, TokenEstimate::default().update("abcde", false));
        assert_eq!(streamed.total, 1);
        assert_eq!(streamed.update("f", true).total, 2);
    }

    #[test]
    fn terminal_handles_split_csi_utf8_controls_and_invalid_bytes() {
        let bytes = "\x1b[?25l中🌊\x1b[38;5;2mabc\x1b[0m \t\n\x07\0".as_bytes();
        for size in 1..=bytes.len() {
            let mut state = TerminalEstimate::default();
            for chunk in bytes.chunks(size) {
                state = unsafe { nw_terminal_estimate(state, chunk.as_ptr(), chunk.len()) };
            }
            assert_eq!(state.quarters, 11, "read size {size}");
        }
        let mut state = TerminalEstimate::default();
        state.update(b"\xffab\x1b[3\nc");
        assert_eq!(state.quarters, 7);
    }

    #[test]
    fn boundary_accepts_empty_messages_and_rejects_invalid_buffers() {
        let state = TokenEstimate::default().update("中", false);
        let invalid = [0xff];
        unsafe {
            assert_eq!(nw_token_estimate(state, invalid.as_ptr(), 1, false), state);
            assert_eq!(nw_token_estimate(state, std::ptr::null(), 1, false), state);
            let empty = nw_token_estimate(state, std::ptr::null(), 0, false);
            assert_eq!(empty.last_quarters, 0);
            assert_eq!(empty.total, 1);
        }
    }
}
