//! The pseudo-random generator used for temporary file names
//! (lily/lily-random.cc).

use std::cell::RefCell;

use lilytub_scheme::{Value, prim};

use crate::scm::assert_type;

/// The 32-bit Mersenne Twister (`std::mt19937`).
struct Mt19937 {
    state: [u32; 624],
    index: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Mt19937 {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            state[i] = 1812433253u32.wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Mt19937 { state, index: 624 }
    }

    fn next(&mut self) -> u32 {
        if self.index >= 624 {
            for i in 0..624 {
                let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
                let mut next = self.state[(i + 397) % 624] ^ (y >> 1);
                if y & 1 != 0 {
                    next ^= 0x9908_b0df;
                }
                self.state[i] = next;
            }
            self.index = 0;
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }
}

const HEX_CHAR_COUNT: usize = 6;
/// The largest file id that fits into `HEX_CHAR_COUNT` characters, plus
/// one (as upstream computes it).
const MAX_FILE_ID: u32 = 2 << (4 * HEX_CHAR_COUNT - 1);

thread_local! {
    // `std::mt19937`'s default seed.
    static RANDGEN: RefCell<Mt19937> = RefCell::new(Mt19937::new(5489));
}

pub fn make_rand_seed() -> u32 {
    let ticks = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    (ticks as u64 ^ lilytub_scheme::process_id() as u64) as u32
}

pub fn set_rand_seed(seed: u32) {
    RANDGEN.with(|r| *r.borrow_mut() = Mt19937::new(seed));
}

/// `file_name` suffixed with a random hexadecimal id.
pub fn make_tmpfile_name(file_name: &str) -> String {
    // Uniform over [0, MAX_FILE_ID]: the range is 2^24 + 1 values, so
    // reject the few draws that would bias the result.
    let range = MAX_FILE_ID as u64 + 1;
    let limit = (1u64 << 32) / range * range;
    let file_id = RANDGEN.with(|r| {
        let mut r = r.borrow_mut();
        loop {
            let draw = r.next() as u64;
            if draw < limit {
                break draw % range;
            }
        }
    });
    format!("{file_name}-{file_id:0width$x}", width = HEX_CHAR_COUNT)
}

pub(crate) fn init() {
    prim!("ly:make-rand-seed", 0, 0, false, |_| Ok(Value::int(make_rand_seed() as i64)));
    prim!("ly:set-rand-seed", 1, 0, false, |a| {
        set_rand_seed(crate::scm::to_i64(a[0]) as u32);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:make-tmpfile-name", 1, 0, false, |a| {
        assert_type(a[0].is_string(), "ly_make_tmpfile_name", 1, a[0], "string")?;
        Ok(Value::string(make_tmpfile_name(&a[0].as_string().unwrap_or_default())))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mersenne_twister_reference_values() {
        // The 10000th output of a default-seeded mt19937 is fixed by the
        // C++ standard.
        let mut r = Mt19937::new(5489);
        assert_eq!(r.next(), 3499211612);
        let mut last = 0;
        for _ in 1..10000 {
            last = r.next();
        }
        assert_eq!(last, 4123659995);
    }

    #[test]
    fn tmpfile_names() {
        let name = make_tmpfile_name("score");
        let (prefix, id) = name.rsplit_once('-').unwrap();
        assert_eq!(prefix, "score");
        assert!(id.len() >= HEX_CHAR_COUNT && id.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
