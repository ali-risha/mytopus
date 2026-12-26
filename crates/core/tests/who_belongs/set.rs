//! A small set of small numbers.
//!
//! The tests look at very many short histories, also in a build without optimization. So the
//! numbers of changes, signers and keys are kept as bits. It behaves like any other set.

use std::fmt;

/// Numbers below 128.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Set(u128);

impl Set {
    pub const EMPTY: Self = Self(0);
    const ROOM: usize = 128;

    pub fn one(number: usize) -> Self {
        assert!(number < Self::ROOM, "too many for this kind of set");
        Self(1 << number)
    }

    /// All numbers below this one.
    pub fn below(number: usize) -> Self {
        (0..number).collect()
    }

    pub fn contains(self, number: usize) -> bool {
        number < Self::ROOM && self.0 >> number & 1 == 1
    }

    pub fn with(self, number: usize) -> Self {
        self.or(Self::one(number))
    }

    pub fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    pub fn is_part_of(self, other: Self) -> bool {
        self.without(other).is_empty()
    }

    /// The numbers from the smallest to the largest.
    pub fn iter(self) -> impl Iterator<Item = usize> {
        let mut rest = self.0;
        std::iter::from_fn(move || {
            let next = (rest != 0).then(|| rest.trailing_zeros() as usize)?;
            rest &= rest - 1;
            Some(next)
        })
    }
}

impl FromIterator<usize> for Set {
    fn from_iter<T: IntoIterator<Item = usize>>(numbers: T) -> Self {
        numbers.into_iter().fold(Self::EMPTY, Self::with)
    }
}

impl fmt::Debug for Set {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}
