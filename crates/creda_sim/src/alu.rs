//! The ALU of RISC-V as a function of numbers: what the `alu` block of
//! the schematic library does, as its cells do it, for words of up to 64
//! bits. It is what those cells are held to, and what a fast model of
//! the block would be.

/// What an ALU gives: its result and its four flags.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Out {
    pub y: u64,
    pub zero: bool,
    pub neg: bool,
    pub carry: bool,
    pub overflow: bool,
}

/// The operations, by code, in the order of the bits of `ops` that keep
/// them: the same table as the schematic's.
const OPS: [u64; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 13, 9, 10, 11, 12, 14, 15];

/// The ALU of `width` bits, 1 to 64, keeping the operations whose bits
/// are set in `ops`, for the code `op` of four bits and the words `a` and
/// `b`, with the carry in `cin`: added by ADD and taken away by SUB. A
/// code of none kept gives 0. A shift is by as many low bits of `b` as it
/// takes to count the bits of a word; ROL turns by that many, less a
/// whole turn. The carry of SUB is 1 when nothing is borrowed: when `a`
/// is at least `b` and the carry in.
pub fn eval(width: u32, ops: u64, op: u64, a: u64, b: u64, cin: bool) -> Out {
    let mask = if width == 64 {
        u64::MAX
    } else {
        (1 << width) - 1
    };
    let (a, b) = (a & mask, b & mask);
    let top = 1u64 << (width - 1);
    let signed = |value: u64| -> i64 {
        // The word as two's complement, sign extended.
        let shift = 64 - width;
        ((value << shift) as i64) >> shift
    };
    let bits = u64::from(width).next_power_of_two().trailing_zeros().max(1);
    let amount = (b & ((1u64 << bits.min(width)) - 1)) as u32;
    let shifted = |value: u64, left: bool| -> u64 {
        if amount >= width {
            0
        } else if left {
            (value << amount) & mask
        } else {
            value >> amount
        }
    };
    let kept = |code: u64| {
        OPS.iter()
            .position(|each| *each == code)
            .is_some_and(|index| ops >> index & 1 == 1)
    };
    let cin = u64::from(cin);
    let sum = u128::from(a) + u128::from(b) + u128::from(cin);
    let difference = a.wrapping_sub(b).wrapping_sub(cin) & mask;
    let y = match op {
        _ if !kept(op) => 0,
        0 => (sum as u64) & mask,
        8 => difference,
        1 => shifted(a, true),
        5 => shifted(a, false),
        13 => {
            let by = amount.min(width - 1);

            if amount >= width && signed(a) < 0 {
                mask
            } else if amount >= width {
                0
            } else {
                (signed(a) >> by) as u64 & mask
            }
        }
        2 => u64::from(signed(a) < signed(b)),
        3 => u64::from(a < b),
        4 => a ^ b,
        6 => a | b,
        7 => a & b,
        // ROL: the bits that leave the top come in at the bottom.
        9 => {
            let by = amount % width;
            if by == 0 {
                a
            } else {
                ((a << by) | (a >> (width - by))) & mask
            }
        }
        10 => {
            if signed(a) < signed(b) {
                a
            } else {
                b
            }
        }
        11 => {
            if signed(a) < signed(b) {
                b
            } else {
                a
            }
        }
        12 => !(a ^ b) & mask,
        14 => (a | !b) & mask,
        15 => a & !b & mask,
        _ => 0,
    };
    let (sa, sb) = (a & top != 0, b & top != 0);
    let (carry, overflow) = match op {
        0 if kept(0) => (sum >> width & 1 == 1, sa == sb && (y & top != 0) != sa),
        8 if kept(8) => (
            u128::from(a) >= u128::from(b) + u128::from(cin),
            sa != sb && (difference & top != 0) != sa,
        ),
        _ => (false, false),
    };
    Out {
        y,
        zero: y == 0,
        neg: y & top != 0,
        carry,
        overflow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_values_worked_out_by_hand() {
        let all = 65535;
        let at = |op, a, b| eval(8, all, op, a, b, false);
        assert_eq!(
            at(0, 0x7f, 1),
            Out {
                y: 0x80,
                zero: false,
                neg: true,
                carry: false,
                overflow: true
            }
        );
        assert_eq!(
            at(0, 0xff, 1),
            Out {
                y: 0,
                zero: true,
                neg: false,
                carry: true,
                overflow: false
            }
        );
        assert_eq!(
            at(8, 3, 5),
            Out {
                y: 0xfe,
                zero: false,
                neg: true,
                carry: false,
                overflow: false
            }
        );
        assert!(at(8, 5, 3).carry, "no borrow");
        assert_eq!(
            at(8, 0x80, 1),
            Out {
                y: 0x7f,
                zero: false,
                neg: false,
                carry: true,
                overflow: true
            }
        );
        assert_eq!(at(13, 0x80, 3).y, 0xf0);
        assert_eq!(at(5, 0x80, 3).y, 0x10);
        assert_eq!(at(1, 0x81, 1).y, 0x02);
        assert_eq!((at(2, 0xff, 1).y, at(3, 0xff, 1).y), (1, 0));
        // The ten of RV32I alone: a code of no operation.
        assert_eq!(eval(8, 1023, 9, 1, 2, false).y, 0, "ROL not kept");
        // ROL: by 3, and by 9 of 8 bits, which is by 1.
        assert_eq!(at(9, 0x81, 3).y, 0x0c);
        assert_eq!(at(9, 0x81, 9).y, 0x03);
        assert_eq!(
            eval(5, all, 9, 0b10001, 6, false).y,
            0b00011,
            "6 of 5 bits is 1"
        );
        // MIN and MAX, signed: -1 is less than 1.
        assert_eq!((at(10, 0xff, 1).y, at(11, 0xff, 1).y), (0xff, 1));
        assert_eq!((at(10, 3, 5).y, at(11, 3, 5).y), (3, 5));
        assert_eq!(at(12, 0x0f, 0x33).y, 0xc3);
        assert_eq!(at(14, 0x0f, 0x33).y, 0xcf);
        assert_eq!(at(15, 0x0f, 0x33).y, 0x0c);
        assert!(
            at(12, 5, 5).neg && !at(12, 5, 5).zero,
            "XNOR of equal words is all ones"
        );
        assert!(!at(9, 0xff, 1).carry, "no carry but of ADD and SUB");
        // ADD left out: 0, and no carry.
        assert_eq!(
            eval(8, all & !1, 0, 0xff, 1, false),
            Out {
                y: 0,
                zero: true,
                neg: false,
                carry: false,
                overflow: false
            }
        );
        // 32 bits shift by five bits of B: 33 is 1.
        assert_eq!(eval(32, all, 1, 1, 33, false).y, 2);
        assert_eq!(eval(64, all, 13, 1 << 63, 63, false).y, u64::MAX);
        // With a carry in: added by ADD, taken away by SUB.
        let with = |op, a, b| eval(8, all, op, a, b, true);
        assert_eq!((with(0, 0xfe, 1).y, with(0, 0xfe, 1).carry), (0, true));
        assert_eq!(
            (with(8, 5, 5).y, with(8, 5, 5).carry),
            (0xff, false),
            "borrowed"
        );
        assert_eq!((with(8, 6, 5).y, with(8, 6, 5).carry), (0, true));
        assert!(with(8, 0x80, 0).overflow, "-128 - 0 - 1");
        assert!(with(0, 0x7f, 0).overflow, "127 + 0 + 1");
        assert_eq!(with(4, 3, 5).y, 6, "the rest do not take it");
    }
}
