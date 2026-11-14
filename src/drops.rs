//! Which raw material each asteroid-a that is broken up leaves: metal or ice, never by chance alone. The first
//! ALTERNATING_DROPS take turns, metal first, so the players get both early on. After that a pattern picked at random
//! once, PATTERN_LENGTH long, comes round over and over. It never has more than MAX_RUN of the same in a row, also where
//! it meets the turns before it and where it starts over.
//! There is one sequence for the whole game, however the asteroid-a breaks up: drilled, chomped or hit.
//! Not here: breaking up asteroids, see asteroids.rs and tools.rs.

use std::sync::Mutex;

use crate::physics::RawMaterial;

// How many drops take turns at the start
const ALTERNATING_DROPS: usize = 10;
// How long the pattern after them is, and how many of the same it has in a row at most
const PATTERN_LENGTH: usize = 12;
const MAX_RUN: usize = 3;

/// The drops so far, and the pattern they follow after the first ALTERNATING_DROPS
struct Drops {
    count: usize,
    pattern: Vec<RawMaterial>,
}

impl Drops {
    fn new() -> Self {
        Self { count: 0, pattern: random_pattern() }
    }

    fn next(&mut self) -> RawMaterial {
        let drop = match self.count {
            count if count < ALTERNATING_DROPS => alternating(count),
            count => self.pattern[(count - ALTERNATING_DROPS) % self.pattern.len()],
        };
        self.count += 1;
        drop
    }
}

/// Metal, ice, metal, ice and so on
fn alternating(index: usize) -> RawMaterial {
    if index % 2 == 0 { RawMaterial::Metal } else { RawMaterial::Ice }
}

/// The other one of metal and ice
fn other(material: RawMaterial) -> RawMaterial {
    if material == RawMaterial::Metal { RawMaterial::Ice } else { RawMaterial::Metal }
}

/// The longest run of the same material in `drops`
fn longest_run(drops: &[RawMaterial]) -> usize {
    drops.chunk_by(|a, b| a == b).map(<[RawMaterial]>::len).max().unwrap_or(0)
}

/// Metal and ice at random, never more than MAX_RUN of the same in a row, also where the turns before it end and where
/// it comes round again
fn random_pattern() -> Vec<RawMaterial> {
    let last_turn = alternating(ALTERNATING_DROPS - 1);
    loop {
        let mut pattern: Vec<RawMaterial> = Vec::with_capacity(PATTERN_LENGTH);
        for _ in 0..PATTERN_LENGTH {
            let pick = if fastrand::bool() { RawMaterial::Metal } else { RawMaterial::Ice };
            let ran_out = pattern.len() >= MAX_RUN && pattern[pattern.len() - MAX_RUN..].iter().all(|drop| *drop == pick);
            pattern.push(if ran_out { other(pick) } else { pick });
        }
        // The seams: after the turns, and from its end round to its start
        let after_turns: Vec<RawMaterial> = std::iter::once(last_turn).chain(pattern.iter().copied()).collect();
        let round: Vec<RawMaterial> = pattern.iter().chain(pattern.iter()).copied().collect();
        if longest_run(&after_turns) <= MAX_RUN && longest_run(&round) <= MAX_RUN {
            return pattern;
        }
    }
}

/// The one sequence of drops for the whole game
static DROPS: Mutex<Option<Drops>> = Mutex::new(None);

/// What the next asteroid-a to break up leaves, see the top of the file
pub(crate) fn next_drop() -> RawMaterial {
    let mut drops = DROPS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    drops.get_or_insert_with(Drops::new).next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_turns_first() {
        let mut drops = Drops::new();
        let first: Vec<RawMaterial> = (0..ALTERNATING_DROPS).map(|_| drops.next()).collect();
        assert_eq!(first[0], RawMaterial::Metal);
        assert!(first.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn never_too_many_in_a_row_and_repeats() {
        for _ in 0..200 {
            let mut drops = Drops::new();
            let all: Vec<RawMaterial> = (0..ALTERNATING_DROPS + PATTERN_LENGTH * 5).map(|_| drops.next()).collect();
            assert!(longest_run(&all) <= MAX_RUN, "{all:?}");
            let after = &all[ALTERNATING_DROPS..];
            assert_eq!(after[..PATTERN_LENGTH], after[PATTERN_LENGTH..PATTERN_LENGTH * 2]);
        }
    }
}
