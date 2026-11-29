//! 4-state values.
//!
//! A value is stored as two bitplanes, `a` and `b`, in the Verilog VPI
//! encoding. A bit is fully known exactly when its `b` plane is zero, so a
//! whole value can be tested for X and Z with one comparison per word.
//!
//! | bit | a | b |
//! | --- | - | - |
//! | 0   | 0 | 0 |
//! | 1   | 1 | 0 |
//! | Z   | 0 | 1 |
//! | X   | 1 | 1 |

use std::fmt;

/// One 4-state bit.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Bit {
    Zero,
    One,
    X,
    Z,
}

impl Bit {
    /// The `(a, b)` plane bits of this value.
    pub const fn planes(self) -> (bool, bool) {
        match self {
            Bit::Zero => (false, false),
            Bit::One => (true, false),
            Bit::Z => (false, true),
            Bit::X => (true, true),
        }
    }

    pub const fn from_planes(a: bool, b: bool) -> Bit {
        match (a, b) {
            (false, false) => Bit::Zero,
            (true, false) => Bit::One,
            (false, true) => Bit::Z,
            (true, true) => Bit::X,
        }
    }

    pub const fn is_known(self) -> bool {
        matches!(self, Bit::Zero | Bit::One)
    }

    pub const fn to_char(self) -> char {
        match self {
            Bit::Zero => '0',
            Bit::One => '1',
            Bit::X => 'x',
            Bit::Z => 'z',
        }
    }

    pub const fn from_char(c: char) -> Option<Bit> {
        match c {
            '0' => Some(Bit::Zero),
            '1' => Some(Bit::One),
            'x' | 'X' => Some(Bit::X),
            'z' | 'Z' => Some(Bit::Z),
            _ => None,
        }
    }
}

/// Number of 64-bit words needed per plane for `width` bits.
pub const fn words(width: u32) -> usize {
    (width as usize).div_ceil(64)
}

/// An owned 4-state value of any width, including zero.
///
/// Bits at and above `width` are always zero in both planes, so two values
/// are equal exactly when their widths and bits are equal.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Value {
    width: u32,
    a: Vec<u64>,
    b: Vec<u64>,
}

impl Value {
    /// A value with every bit set to `bit`.
    pub fn filled(width: u32, bit: Bit) -> Value {
        let (a, b) = bit.planes();
        let plane = |on: bool| vec![if on { u64::MAX } else { 0 }; words(width)];
        let mut value = Value {
            width,
            a: plane(a),
            b: plane(b),
        };
        value.mask_top();
        value
    }

    pub fn zeros(width: u32) -> Value {
        Value::filled(width, Bit::Zero)
    }

    /// The low `width` bits of `number`, zero extended if `width` exceeds 64.
    pub fn from_u64(width: u32, number: u64) -> Value {
        let mut value = Value::zeros(width);
        if let Some(word) = value.a.first_mut() {
            *word = number;
        }
        value.mask_top();
        value
    }

    /// Builds a value from its two bitplanes, least significant word first.
    /// Bits at and above `width` are cleared.
    pub fn from_planes(width: u32, a: Vec<u64>, b: Vec<u64>) -> Value {
        assert!(
            a.len() == words(width) && b.len() == words(width),
            "a {width}-bit value needs {} words per plane",
            words(width)
        );
        let mut value = Value { width, a, b };
        value.mask_top();
        value
    }

    /// Builds a value from bits given least significant first.
    pub fn from_bits(bits: impl IntoIterator<Item = Bit>) -> Value {
        let bits: Vec<Bit> = bits.into_iter().collect();
        let width = u32::try_from(bits.len()).expect("value wider than u32::MAX bits");
        let mut value = Value::zeros(width);
        for (index, bit) in bits.into_iter().enumerate() {
            value.set_bit(index as u32, bit);
        }
        value
    }

    /// Parses a string of `0 1 x z` written most significant bit first, the
    /// way Verilog and Yosys print constants. The empty string is the
    /// zero-width value.
    pub fn from_binary_str(text: &str) -> Option<Value> {
        let bits: Option<Vec<Bit>> = text.chars().rev().map(Bit::from_char).collect();
        bits.map(Value::from_bits)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    /// The `a` plane, least significant word first.
    pub fn a_words(&self) -> &[u64] {
        &self.a
    }

    /// The `b` plane, least significant word first.
    pub fn b_words(&self) -> &[u64] {
        &self.b
    }

    pub fn bit(&self, index: u32) -> Bit {
        assert!(
            index < self.width,
            "bit {index} of a {}-bit value",
            self.width
        );
        let (word, shift) = (index as usize / 64, index % 64);
        Bit::from_planes(
            self.a[word] >> shift & 1 == 1,
            self.b[word] >> shift & 1 == 1,
        )
    }

    pub fn set_bit(&mut self, index: u32, bit: Bit) {
        assert!(
            index < self.width,
            "bit {index} of a {}-bit value",
            self.width
        );
        let (word, mask) = (index as usize / 64, 1u64 << (index % 64));
        let (a, b) = bit.planes();
        let set = |plane: &mut u64, on: bool| {
            if on {
                *plane |= mask;
            } else {
                *plane &= !mask;
            }
        };
        set(&mut self.a[word], a);
        set(&mut self.b[word], b);
    }

    /// The bits, least significant first.
    pub fn bits(&self) -> impl DoubleEndedIterator<Item = Bit> + '_ {
        (0..self.width).map(|index| self.bit(index))
    }

    /// True when no bit is X or Z.
    pub fn is_known(&self) -> bool {
        self.b.iter().all(|&word| word == 0)
    }

    /// The value as an integer, if it is fully known and fits.
    pub fn to_u64(&self) -> Option<u64> {
        let fits = self.a.iter().skip(1).all(|&word| word == 0);
        (self.is_known() && fits).then(|| self.a.first().copied().unwrap_or(0))
    }

    /// `width` bits starting at bit `offset`.
    pub fn slice(&self, offset: u32, width: u32) -> Value {
        assert!(
            offset
                .checked_add(width)
                .is_some_and(|end| end <= self.width),
            "slice [{offset} +: {width}] of a {}-bit value",
            self.width
        );
        Value::from_bits((offset..offset + width).map(|index| self.bit(index)))
    }

    /// Joins values into one, the first part being least significant.
    pub fn concat<'a>(parts: impl IntoIterator<Item = &'a Value>) -> Value {
        Value::from_bits(parts.into_iter().flat_map(Value::bits))
    }

    fn mask_top(&mut self) {
        let used = self.width % 64;
        if used != 0 {
            let mask = (1u64 << used) - 1;
            for plane in [&mut self.a, &mut self.b] {
                if let Some(word) = plane.last_mut() {
                    *word &= mask;
                }
            }
        }
    }
}

impl FromIterator<Bit> for Value {
    fn from_iter<I: IntoIterator<Item = Bit>>(bits: I) -> Value {
        Value::from_bits(bits)
    }
}

/// Binary digits, most significant first, with no prefix.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.bits()
            .rev()
            .try_for_each(|bit| write!(f, "{}", bit.to_char()))
    }
}

/// Verilog style, such as `4'b01xz`.
impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}'b{self}", self.width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn bit() -> impl Strategy<Value = Bit> {
        prop_oneof![Just(Bit::Zero), Just(Bit::One), Just(Bit::X), Just(Bit::Z)]
    }

    /// Widths chosen to cross the one and two word boundaries.
    fn bits() -> impl Strategy<Value = Vec<Bit>> {
        prop::collection::vec(bit(), 0..200)
    }

    /// Bits above the width must be zero, or equality and `is_known` break.
    fn is_canonical(value: &Value) -> bool {
        let used = value.width() % 64;
        let top_clear =
            |plane: &[u64]| used == 0 || plane.last().is_none_or(|word| word >> used == 0);
        value.a_words().len() == words(value.width())
            && value.b_words().len() == words(value.width())
            && top_clear(value.a_words())
            && top_clear(value.b_words())
    }

    #[test]
    fn encoding_matches_vpi() {
        assert_eq!(Bit::Zero.planes(), (false, false));
        assert_eq!(Bit::One.planes(), (true, false));
        assert_eq!(Bit::Z.planes(), (false, true));
        assert_eq!(Bit::X.planes(), (true, true));
    }

    #[test]
    fn zero_width() {
        let empty = Value::zeros(0);
        assert_eq!(empty.width(), 0);
        assert!(empty.is_known());
        assert_eq!(empty.to_u64(), Some(0));
        assert_eq!(empty.to_string(), "");
        assert_eq!(Value::from_binary_str(""), Some(empty));
    }

    #[test]
    fn prints_most_significant_first() {
        let value = Value::from_binary_str("01xz").unwrap();
        assert_eq!(value.bit(0), Bit::Z);
        assert_eq!(value.bit(3), Bit::Zero);
        assert_eq!(format!("{value:?}"), "4'b01xz");
        assert_eq!(Value::from_binary_str("012"), None);
    }

    #[test]
    fn from_u64_truncates_and_extends() {
        assert_eq!(Value::from_u64(4, 0xff).to_u64(), Some(0xf));
        assert_eq!(Value::from_u64(64, u64::MAX).to_u64(), Some(u64::MAX));
        let wide = Value::from_u64(100, u64::MAX);
        assert_eq!(wide.bit(63), Bit::One);
        assert_eq!(wide.bit(64), Bit::Zero);
    }

    proptest! {
        #[test]
        fn bits_round_trip(bits in bits()) {
            let value = Value::from_bits(bits.clone());
            prop_assert_eq!(value.width() as usize, bits.len());
            prop_assert_eq!(value.bits().collect::<Vec<_>>(), bits);
            prop_assert!(is_canonical(&value));
        }

        #[test]
        fn planes_round_trip(bits in bits()) {
            let value = Value::from_bits(bits);
            let rebuilt = Value::from_planes(
                value.width(),
                value.a_words().to_vec(),
                value.b_words().to_vec(),
            );
            prop_assert_eq!(rebuilt, value);
        }

        #[test]
        fn text_round_trips(bits in bits()) {
            let value = Value::from_bits(bits);
            prop_assert_eq!(Value::from_binary_str(&value.to_string()), Some(value));
        }

        #[test]
        fn known_means_no_x_or_z(bits in bits()) {
            let value = Value::from_bits(bits.clone());
            prop_assert_eq!(value.is_known(), bits.iter().all(|bit| bit.is_known()));
        }

        #[test]
        fn filled_is_canonical(width in 0u32..200, bit in bit()) {
            let value = Value::filled(width, bit);
            prop_assert!(is_canonical(&value));
            prop_assert!(value.bits().all(|each| each == bit));
        }

        #[test]
        fn set_bit_changes_one_bit(bits in bits(), index in any::<prop::sample::Index>(), bit in bit()) {
            prop_assume!(!bits.is_empty());
            let index = index.index(bits.len());
            let mut value = Value::from_bits(bits.clone());
            value.set_bit(index as u32, bit);
            let mut expected = bits;
            expected[index] = bit;
            prop_assert_eq!(value.bits().collect::<Vec<_>>(), expected);
            prop_assert!(is_canonical(&value));
        }

        #[test]
        fn slices_rejoin(bits in bits(), cut in any::<prop::sample::Index>()) {
            let value = Value::from_bits(bits);
            let cut = cut.index(value.width() as usize + 1) as u32;
            let low = value.slice(0, cut);
            let high = value.slice(cut, value.width() - cut);
            prop_assert!(is_canonical(&low) && is_canonical(&high));
            prop_assert_eq!(Value::concat([&low, &high]), value);
        }

        #[test]
        fn to_u64_agrees_with_from_u64(width in 0u32..=64, number in any::<u64>()) {
            let masked = if width == 64 { number } else { number & ((1u64 << width) - 1) };
            prop_assert_eq!(Value::from_u64(width, number).to_u64(), Some(masked));
        }
    }
}
