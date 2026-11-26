//! Unsigned multi-word integers for fully known values.
//!
//! A number is a slice of 64-bit limbs, least significant first. Every
//! operation works modulo two to the power of the limb count times 64;
//! callers truncate to the bit width they want.

use std::cmp::Ordering;

pub fn is_zero(x: &[u64]) -> bool {
    x.iter().all(|&limb| limb == 0)
}

pub fn bit(x: &[u64], index: u32) -> bool {
    x.get(index as usize / 64)
        .is_some_and(|limb| limb >> (index % 64) & 1 == 1)
}

pub fn compare(x: &[u64], y: &[u64]) -> Ordering {
    debug_assert_eq!(x.len(), y.len());
    x.iter().rev().cmp(y.iter().rev())
}

pub fn add(x: &[u64], y: &[u64]) -> Vec<u64> {
    debug_assert_eq!(x.len(), y.len());
    let mut carry = false;
    x.iter()
        .zip(y)
        .map(|(&a, &b)| {
            let (sum, c1) = a.overflowing_add(b);
            let (sum, c2) = sum.overflowing_add(carry.into());
            carry = c1 || c2;
            sum
        })
        .collect()
}

/// Two's complement negation.
pub fn negate(x: &[u64]) -> Vec<u64> {
    let mut carry = true;
    x.iter()
        .map(|&limb| {
            let (sum, c) = (!limb).overflowing_add(carry.into());
            carry = c;
            sum
        })
        .collect()
}

pub fn subtract(x: &[u64], y: &[u64]) -> Vec<u64> {
    add(x, &negate(y))
}

pub fn multiply(x: &[u64], y: &[u64]) -> Vec<u64> {
    debug_assert_eq!(x.len(), y.len());
    let mut product = vec![0u64; x.len()];
    for (i, &a) in x.iter().enumerate() {
        let mut carry = 0u128;
        for (j, &b) in y.iter().enumerate().take(x.len() - i) {
            let total = u128::from(a) * u128::from(b) + u128::from(product[i + j]) + carry;
            product[i + j] = total as u64;
            carry = total >> 64;
        }
    }
    product
}

/// Quotient and remainder of `x / y`, which must not be zero.
pub fn divide(x: &[u64], y: &[u64]) -> (Vec<u64>, Vec<u64>) {
    debug_assert_eq!(x.len(), y.len());
    debug_assert!(!is_zero(y));
    let mut quotient = vec![0u64; x.len()];
    let mut remainder = vec![0u64; x.len()];
    for index in (0..x.len() as u32 * 64).rev() {
        // remainder = remainder * 2 + next bit of x
        let mut carry = u64::from(bit(x, index));
        for limb in &mut remainder {
            let next = *limb >> 63;
            *limb = *limb << 1 | carry;
            carry = next;
        }
        if carry == 1 || compare(&remainder, y) != Ordering::Less {
            remainder = subtract(&remainder, y);
            quotient[index as usize / 64] |= 1 << (index % 64);
        }
    }
    (quotient, remainder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn wide(x: u128) -> Vec<u64> {
        vec![x as u64, (x >> 64) as u64]
    }

    proptest! {
        #[test]
        fn matches_u128(x in any::<u128>(), y in any::<u128>()) {
            prop_assert_eq!(add(&wide(x), &wide(y)), wide(x.wrapping_add(y)));
            prop_assert_eq!(subtract(&wide(x), &wide(y)), wide(x.wrapping_sub(y)));
            prop_assert_eq!(negate(&wide(x)), wide(x.wrapping_neg()));
            prop_assert_eq!(multiply(&wide(x), &wide(y)), wide(x.wrapping_mul(y)));
            prop_assert_eq!(compare(&wide(x), &wide(y)), x.cmp(&y));
            if y != 0 {
                prop_assert_eq!(divide(&wide(x), &wide(y)), (wide(x / y), wide(x % y)));
            }
        }

        #[test]
        fn divides_small_by_large(x in any::<u64>(), y in 1u128..) {
            let x = u128::from(x);
            prop_assert_eq!(divide(&wide(x), &wide(y)), (wide(x / y), wide(x % y)));
        }
    }
}
