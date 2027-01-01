//! Rate of the player subscription. The first state goes at once, then at most
//! four a second, and the last state always arrives.

use crate::limits::SAI_STATE_GAP_MS;

/// What the forwarder does with one change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Send this state now.
    Send,
    /// Hold it until the gap has passed.
    Hold,
}

/// `last_sent_ms` is `None` before the first message.
pub fn pace(last_sent_ms: Option<u64>, now_ms: u64) -> Pace {
    match last_sent_ms {
        None => Pace::Send,
        Some(last) if now_ms.saturating_sub(last) >= SAI_STATE_GAP_MS => Pace::Send,
        Some(_) => Pace::Hold,
    }
}

/// Milliseconds still to wait before a held state may go.
pub fn wait_ms(last_sent_ms: u64, now_ms: u64) -> u64 {
    SAI_STATE_GAP_MS.saturating_sub(now_ms.saturating_sub(last_sent_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sai_ipc_the_first_message_is_the_state() {
        assert_eq!(pace(None, 0), Pace::Send);
        assert_eq!(pace(None, 10_000), Pace::Send);
    }

    #[test]
    fn sai_ipc_at_most_four_messages_a_second_and_the_last_one_arrives() {
        assert_eq!(pace(Some(1_000), 1_000), Pace::Hold);
        assert_eq!(pace(Some(1_000), 1_249), Pace::Hold);
        assert_eq!(wait_ms(1_000, 1_100), 150);
        assert_eq!(pace(Some(1_000), 1_250), Pace::Send);
        // A held change is the one that goes when the gap ends, so the last
        // state is never dropped.
        assert_eq!(wait_ms(1_000, 1_250), 0);
        let mut sent = 0;
        let mut last = None;
        for now in [0, 10, 20, 30, 40, 250, 260, 500] {
            if pace(last, now) == Pace::Send {
                sent += 1;
                last = Some(now);
            }
        }
        assert_eq!(sent, 3);
    }
}
