//! Money is integer paise (`i64`). Never floats.

use std::fmt;
use std::ops::{Add, Neg, Sub};

/// An amount in paise. Signed: positive = money to the seller, negative = money charged to the seller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Paise(pub i64);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MoneyError {
    #[error("amount is empty")]
    Empty,
    #[error("invalid amount: {0}")]
    Invalid(String),
    #[error("amount out of range")]
    Overflow,
}

impl Paise {
    pub const ZERO: Paise = Paise(0);

    pub fn from_rupees(rupees: i64) -> Result<Paise, MoneyError> {
        rupees
            .checked_mul(100)
            .map(Paise)
            .ok_or(MoneyError::Overflow)
    }

    pub fn checked_add(self, o: Paise) -> Option<Paise> {
        self.0.checked_add(o.0).map(Paise)
    }

    /// Parse "1234", "1,23,456.7", "-50.25" (max two decimal places). Rejects anything else.
    pub fn parse(s: &str) -> Result<Paise, MoneyError> {
        let t = s.trim();
        if t.is_empty() {
            return Err(MoneyError::Empty);
        }
        let (neg, body) = match t.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, t),
        };
        let bad = || MoneyError::Invalid(s.to_string());
        let (int_part, frac_part) = match body.split_once('.') {
            Some((i, f)) => (i, f),
            None => (body, ""),
        };
        if frac_part.len() > 2 || !frac_part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        let int_digits: String = int_part.chars().filter(|c| *c != ',').collect();
        if int_digits.is_empty() && frac_part.is_empty() {
            return Err(bad());
        }
        if !int_digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        let rupees: i64 = if int_digits.is_empty() {
            0
        } else {
            int_digits.parse().map_err(|_| MoneyError::Overflow)?
        };
        let frac: i64 = match frac_part.len() {
            0 => 0,
            1 => frac_part.parse::<i64>().map_err(|_| bad())? * 10,
            _ => frac_part.parse::<i64>().map_err(|_| bad())?,
        };
        let total = rupees
            .checked_mul(100)
            .and_then(|p| p.checked_add(frac))
            .ok_or(MoneyError::Overflow)?;
        Ok(Paise(if neg { -total } else { total }))
    }

    /// Indian grouping with two decimals, e.g. `1,00,000.00`. No currency symbol.
    pub fn format_indian(self) -> String {
        let abs = self.0.unsigned_abs();
        let (rupees, paise) = (abs / 100, abs % 100);
        let digits = rupees.to_string();
        let n = digits.len();
        let mut out = String::new();
        for (i, ch) in digits.chars().enumerate() {
            let remaining = n - i;
            // comma before the last 3 digits, then before every 2 digits after that
            if i > 0 && (remaining == 3 || (remaining > 3 && (remaining - 3) % 2 == 0)) {
                out.push(',');
            }
            out.push(ch);
        }
        format!("{}{}.{:02}", if self.0 < 0 { "-" } else { "" }, out, paise)
    }
}

impl Add for Paise {
    type Output = Paise;
    fn add(self, o: Paise) -> Paise {
        Paise(self.0 + o.0)
    }
}
impl Sub for Paise {
    type Output = Paise;
    fn sub(self, o: Paise) -> Paise {
        Paise(self.0 - o.0)
    }
}
impl Neg for Paise {
    type Output = Paise;
    fn neg(self) -> Paise {
        Paise(-self.0)
    }
}
impl fmt::Display for Paise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_indian())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn formats_lakh_crore() {
        assert_eq!(Paise(0).format_indian(), "0.00");
        assert_eq!(Paise(99_900).format_indian(), "999.00");
        assert_eq!(Paise(100_000).format_indian(), "1,000.00");
        assert_eq!(Paise(10_000_000).format_indian(), "1,00,000.00");
        assert_eq!(Paise(1_234_567_890).format_indian(), "1,23,45,678.90");
        assert_eq!(Paise(-5).format_indian(), "-0.05");
    }

    #[test]
    fn parses() {
        assert_eq!(Paise::parse("1,00,000.5"), Ok(Paise(10_000_050)));
        assert_eq!(Paise::parse("-50.25"), Ok(Paise(-5025)));
        assert_eq!(Paise::parse(".5"), Ok(Paise(50)));
        assert!(Paise::parse("1.234").is_err());
        assert!(Paise::parse("abc").is_err());
        assert_eq!(Paise::parse(" "), Err(MoneyError::Empty));
        assert_eq!(
            Paise::parse("99999999999999999999"),
            Err(MoneyError::Overflow)
        );
    }

    proptest! {
        #[test]
        fn format_parse_roundtrip(p in -1_000_000_000_000_000i64..1_000_000_000_000_000i64) {
            prop_assert_eq!(Paise::parse(&Paise(p).format_indian()), Ok(Paise(p)));
        }
    }
}
