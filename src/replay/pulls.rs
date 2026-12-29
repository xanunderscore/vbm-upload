use std::collections::HashSet;

/// slots 0-7 are the recording player's own party, the rest are the other alliances
const PARTY_SIZE: usize = 8;

/// a jump longer than this between two frames is a misread, not a real frame
const MAX_FRAME_GAP_SECS: u64 = 3600;

/// Measures pulls, where a pull is a stretch of time with at least one party member in combat. The whole party counts
/// because the recording player can be late to a fight.
#[derive(Debug, Default)]
pub struct PullTimer {
    frequency: u64,
    now: u64,
    party: [u64; PARTY_SIZE],
    in_combat: HashSet<u64>,
    pull_start: Option<u64>,
    longest: u64,
}

impl PullTimer {
    pub fn set_frequency(&mut self, frequency: u64) {
        if self.frequency == 0 {
            self.frequency = frequency;
        }
    }

    pub fn advance(&mut self, qpc: u64) {
        let max_gap = self.frequency.saturating_mul(MAX_FRAME_GAP_SECS);
        if self.now == 0 || qpc.checked_sub(self.now).is_some_and(|gap| gap < max_gap) {
            self.now = qpc;
        }
    }

    pub fn set_party_slot(&mut self, slot: i32, instance: u64) {
        if let Some(member) = usize::try_from(slot).ok().and_then(|s| self.party.get_mut(s)) {
            *member = instance;
            self.update();
        }
    }

    pub fn set_combat(&mut self, instance: u64, in_combat: bool) {
        if in_combat {
            self.in_combat.insert(instance);
        } else {
            self.in_combat.remove(&instance);
        }
        self.update();
    }

    /// Ends any pull in progress and returns the longest one since the last call, in seconds.
    pub fn finish(&mut self) -> i32 {
        self.in_combat.clear();
        self.update();
        let longest = std::mem::take(&mut self.longest);
        longest
            .checked_div(self.frequency)
            .and_then(|secs| i32::try_from(secs).ok())
            .unwrap_or(0)
    }

    fn update(&mut self) {
        let fighting = self.party.iter().any(|m| *m != 0 && self.in_combat.contains(m));
        match self.pull_start {
            None if fighting => self.pull_start = Some(self.now),
            Some(start) if !fighting => {
                self.longest = self.longest.max(self.now - start);
                self.pull_start = None;
            }
            _ => {}
        }
    }
}

#[test]
fn test_longest_pull() {
    let mut pulls = PullTimer::default();
    pulls.set_frequency(10);
    pulls.advance(1000);
    pulls.set_party_slot(0, 1);
    pulls.set_party_slot(1, 2);
    pulls.set_party_slot(8, 3);

    // 20 seconds, the second player starts it and the first one finishes it
    pulls.set_combat(2, true);
    pulls.advance(1100);
    pulls.set_combat(1, true);
    pulls.set_combat(2, false);
    pulls.advance(1200);
    pulls.set_combat(1, false);

    // someone from another alliance doesn't count
    pulls.set_combat(3, true);
    pulls.advance(1900);
    pulls.set_combat(3, false);

    // neither does a misread frame
    pulls.set_combat(1, true);
    pulls.advance(u64::MAX);
    pulls.advance(1950);
    pulls.set_combat(1, false);
    assert_eq!(pulls.finish(), 20);

    // a pull that is still going gets cut at the last frame, and earlier pulls are forgotten
    pulls.set_combat(1, true);
    pulls.advance(2030);
    assert_eq!(pulls.finish(), 8);
    assert_eq!(pulls.finish(), 0);
}
