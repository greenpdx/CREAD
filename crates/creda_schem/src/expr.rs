//! Parameter expressions: what a width or a parameter value may be.
//!
//! The grammar is small and fixed: unsigned integers, parameter names,
//! `+ - * /`, parentheses, and `clog2()`. It is a subset of Verilog's, so
//! an expression can be exported to Verilog as written.

use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Expr {
    Int(u64),
    /// A parameter of the enclosing module.
    Name(String),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
    Div(Box<Expr>, Box<Expr>),
    /// The number of bits needed to count to the operand: the smallest
    /// `n` with `2^n` at least the operand. 0 for 0 and for 1.
    Clog2(Box<Expr>),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ExprError {
    /// Not an expression. `at` is the byte it went wrong at.
    Syntax {
        at: usize,
        what: String,
    },
    /// A name that is not a parameter here.
    Unknown(String),
    DivideByZero,
    /// A subtraction whose result would be below zero.
    Negative,
    /// A result that does not fit in 64 bits.
    Overflow,
}

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExprError::Syntax { at, what } => write!(f, "{what} at character {}", at + 1),
            ExprError::Unknown(name) => write!(f, "`{name}` is not a parameter here"),
            ExprError::DivideByZero => f.write_str("division by zero"),
            ExprError::Negative => f.write_str("the result would be negative"),
            ExprError::Overflow => f.write_str("the result is too large"),
        }
    }
}

impl std::error::Error for ExprError {}

impl From<u64> for Expr {
    fn from(number: u64) -> Expr {
        Expr::Int(number)
    }
}

impl Expr {
    pub fn name(name: &str) -> Expr {
        Expr::Name(name.to_owned())
    }

    /// The expression with each name replaced by what `with` gives for
    /// it; a name it gives nothing for is kept.
    pub fn substitute(&self, with: &dyn Fn(&str) -> Option<Expr>) -> Expr {
        let both =
            |a: &Expr, b: &Expr| (Box::new(a.substitute(with)), Box::new(b.substitute(with)));
        match self {
            Expr::Int(number) => Expr::Int(*number),
            Expr::Name(name) => with(name).unwrap_or_else(|| self.clone()),
            Expr::Add(a, b) => {
                let (a, b) = both(a, b);
                Expr::Add(a, b)
            }
            Expr::Sub(a, b) => {
                let (a, b) = both(a, b);
                Expr::Sub(a, b)
            }
            Expr::Mul(a, b) => {
                let (a, b) = both(a, b);
                Expr::Mul(a, b)
            }
            Expr::Div(a, b) => {
                let (a, b) = both(a, b);
                Expr::Div(a, b)
            }
            Expr::Clog2(inner) => Expr::Clog2(Box::new(inner.substitute(with))),
        }
    }

    /// The value, if the expression is a plain number.
    pub fn as_int(&self) -> Option<u64> {
        match self {
            Expr::Int(number) => Some(*number),
            _ => None,
        }
    }

    pub fn parse(text: &str) -> Result<Expr, ExprError> {
        let mut parser = Parser {
            text: text.as_bytes(),
            at: 0,
        };
        let expr = parser.sum()?;
        parser.skip_space();
        match parser.at == parser.text.len() {
            true => Ok(expr),
            false => Err(parser.error("unexpected text")),
        }
    }

    /// The value, with `params` giving the value of each parameter.
    pub fn eval(&self, params: &BTreeMap<String, u64>) -> Result<u64, ExprError> {
        let both = |a: &Expr, b: &Expr| Ok((a.eval(params)?, b.eval(params)?));
        match self {
            Expr::Int(number) => Ok(*number),
            Expr::Name(name) => params
                .get(name)
                .copied()
                .ok_or_else(|| ExprError::Unknown(name.clone())),
            Expr::Add(a, b) => {
                both(a, b).and_then(|(a, b)| a.checked_add(b).ok_or(ExprError::Overflow))
            }
            Expr::Sub(a, b) => {
                both(a, b).and_then(|(a, b)| a.checked_sub(b).ok_or(ExprError::Negative))
            }
            Expr::Mul(a, b) => {
                both(a, b).and_then(|(a, b)| a.checked_mul(b).ok_or(ExprError::Overflow))
            }
            Expr::Div(a, b) => {
                both(a, b).and_then(|(a, b)| a.checked_div(b).ok_or(ExprError::DivideByZero))
            }
            Expr::Clog2(a) => Ok(match a.eval(params)? {
                0 | 1 => 0,
                number => u64::from(64 - (number - 1).leading_zeros()),
            }),
        }
    }

    /// How tightly the outermost operator binds.
    fn precedence(&self) -> u8 {
        match self {
            Expr::Add(..) | Expr::Sub(..) => 1,
            Expr::Mul(..) | Expr::Div(..) => 2,
            Expr::Int(_) | Expr::Name(_) | Expr::Clog2(_) => 3,
        }
    }
}

/// The one way an expression is written: single spaces around `+` and
/// `-`, none around `*` and `/`, and only the parentheses it needs.
/// Parsing this text gives back the same expression.
impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let binary = |f: &mut fmt::Formatter<'_>, a: &Expr, op: &str, b: &Expr| {
            let own = self.precedence();
            // Operators group to the left, so a right operand of the same
            // precedence needs its parentheses.
            match a.precedence() < own {
                true => write!(f, "({a})")?,
                false => write!(f, "{a}")?,
            }
            f.write_str(op)?;
            match b.precedence() <= own {
                true => write!(f, "({b})"),
                false => write!(f, "{b}"),
            }
        };
        match self {
            Expr::Int(number) => write!(f, "{number}"),
            Expr::Name(name) => f.write_str(name),
            Expr::Add(a, b) => binary(f, a, " + ", b),
            Expr::Sub(a, b) => binary(f, a, " - ", b),
            Expr::Mul(a, b) => binary(f, a, "*", b),
            Expr::Div(a, b) => binary(f, a, "/", b),
            Expr::Clog2(a) => write!(f, "clog2({a})"),
        }
    }
}

struct Parser<'a> {
    text: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn error(&self, what: &str) -> ExprError {
        ExprError::Syntax {
            at: self.at,
            what: what.to_owned(),
        }
    }

    fn skip_space(&mut self) {
        while self.text.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    /// Takes `byte` if it is next, after any space.
    fn take(&mut self, byte: u8) -> bool {
        self.skip_space();
        let found = self.text.get(self.at) == Some(&byte);
        self.at += usize::from(found);
        found
    }

    fn sum(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.product()?;
        loop {
            left = if self.take(b'+') {
                Expr::Add(Box::new(left), Box::new(self.product()?))
            } else if self.take(b'-') {
                Expr::Sub(Box::new(left), Box::new(self.product()?))
            } else {
                return Ok(left);
            };
        }
    }

    fn product(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.atom()?;
        loop {
            left = if self.take(b'*') {
                Expr::Mul(Box::new(left), Box::new(self.atom()?))
            } else if self.take(b'/') {
                Expr::Div(Box::new(left), Box::new(self.atom()?))
            } else {
                return Ok(left);
            };
        }
    }

    fn atom(&mut self) -> Result<Expr, ExprError> {
        if self.take(b'(') {
            let inner = self.sum()?;
            return match self.take(b')') {
                true => Ok(inner),
                false => Err(self.error("expected `)`")),
            };
        }
        let start = self.at;
        let word = |parser: &mut Self, allowed: fn(&u8) -> bool| {
            while parser.text.get(parser.at).is_some_and(allowed) {
                parser.at += 1;
            }
            std::str::from_utf8(&parser.text[start..parser.at])
                .expect("ASCII")
                .to_owned()
        };
        match self.text.get(self.at) {
            Some(byte) if byte.is_ascii_digit() => {
                let digits = word(self, u8::is_ascii_digit);
                digits
                    .parse()
                    .map(Expr::Int)
                    .map_err(|_| ExprError::Syntax {
                        at: start,
                        what: "a number too large".into(),
                    })
            }
            Some(byte) if byte.is_ascii_alphabetic() || *byte == b'_' => {
                let name = word(self, |byte| byte.is_ascii_alphanumeric() || *byte == b'_');
                if name != "clog2" {
                    return Ok(Expr::Name(name));
                }
                if !self.take(b'(') {
                    return Err(self.error("expected `(` after clog2"));
                }
                let inner = self.sum()?;
                match self.take(b')') {
                    true => Ok(Expr::Clog2(Box::new(inner))),
                    false => Err(self.error("expected `)`")),
                }
            }
            Some(_) => Err(self.error("expected a number, a name or `(`")),
            None => Err(self.error("the expression ends too soon")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn params(pairs: &[(&str, u64)]) -> BTreeMap<String, u64> {
        pairs
            .iter()
            .map(|&(name, value)| (name.to_owned(), value))
            .collect()
    }

    fn value(text: &str, pairs: &[(&str, u64)]) -> Result<u64, ExprError> {
        Expr::parse(text).unwrap().eval(&params(pairs))
    }

    #[test]
    fn evaluates() {
        assert_eq!(value("8", &[]), Ok(8));
        assert_eq!(value("WIDTH - 1", &[("WIDTH", 32)]), Ok(31));
        assert_eq!(value("2 + 3*4", &[]), Ok(14));
        assert_eq!(value("(2 + 3)*4", &[]), Ok(20));
        assert_eq!(value("10 - 4 - 3", &[]), Ok(3));
        assert_eq!(value("10 - (4 - 3)", &[]), Ok(9));
        assert_eq!(value("17/4", &[]), Ok(4));
        assert_eq!(
            value("A*B + clog2(DEPTH)", &[("A", 2), ("B", 8), ("DEPTH", 1024)]),
            Ok(26)
        );
        for (number, bits) in [
            (0, 0),
            (1, 0),
            (2, 1),
            (3, 2),
            (4, 2),
            (5, 3),
            (1024, 10),
            (1025, 11),
        ] {
            assert_eq!(
                value("clog2(N)", &[("N", number)]),
                Ok(bits),
                "clog2({number})"
            );
        }
    }

    #[test]
    fn reports_what_is_wrong() {
        assert_eq!(value("W", &[]), Err(ExprError::Unknown("W".into())));
        assert_eq!(value("1/0", &[]), Err(ExprError::DivideByZero));
        assert_eq!(value("3 - 4", &[]), Err(ExprError::Negative));
        assert_eq!(
            value("18446744073709551615 + 1", &[]),
            Err(ExprError::Overflow)
        );
        let error = |text: &str| Expr::parse(text).unwrap_err().to_string();
        assert_eq!(error("2 +"), "the expression ends too soon at character 4");
        assert_eq!(error("(2 + 3"), "expected `)` at character 7");
        assert_eq!(error("2 3"), "unexpected text at character 3");
        assert_eq!(error("clog2 4"), "expected `(` after clog2 at character 7");
        assert_eq!(
            error("2 ** 3"),
            "expected a number, a name or `(` at character 4"
        );
        assert_eq!(
            error("99999999999999999999"),
            "a number too large at character 1"
        );
    }

    #[test]
    fn prints_one_way() {
        for (written, printed) in [
            ("  WIDTH-1 ", "WIDTH - 1"),
            ("a+b*c", "a + b*c"),
            ("(a+b)*c", "(a + b)*c"),
            ("a-(b-c)", "a - (b - c)"),
            ("(a-b)-c", "a - b - c"),
            ("a/(b*c)", "a/(b*c)"),
            ("((a))", "a"),
            ("clog2( DEPTH )+1", "clog2(DEPTH) + 1"),
        ] {
            assert_eq!(
                Expr::parse(written).unwrap().to_string(),
                printed,
                "{written}"
            );
        }
    }

    fn expr() -> impl Strategy<Value = Expr> {
        let leaf = prop_oneof![
            any::<u32>().prop_map(|number| Expr::Int(number.into())),
            "[A-Za-z_][A-Za-z0-9_]{0,6}"
                .prop_filter("not the function", |name| name != "clog2")
                .prop_map(Expr::Name),
        ];
        leaf.prop_recursive(4, 24, 2, |inner| {
            let pair = (inner.clone(), inner.clone());
            prop_oneof![
                pair.clone()
                    .prop_map(|(a, b)| Expr::Add(Box::new(a), Box::new(b))),
                pair.clone()
                    .prop_map(|(a, b)| Expr::Sub(Box::new(a), Box::new(b))),
                pair.clone()
                    .prop_map(|(a, b)| Expr::Mul(Box::new(a), Box::new(b))),
                pair.prop_map(|(a, b)| Expr::Div(Box::new(a), Box::new(b))),
                inner.prop_map(|a| Expr::Clog2(Box::new(a))),
            ]
        })
    }

    proptest! {
        #[test]
        fn printing_then_parsing_gives_the_same_expression(expr in expr()) {
            prop_assert_eq!(Expr::parse(&expr.to_string()), Ok(expr));
        }
    }
}
