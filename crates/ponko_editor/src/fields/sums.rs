//! What can be typed into a number field: a number, a sum (`3*2`,
//! `(10+2)/4`), or a change to what is there (`+1`, `*2`, `/2`).

/// A change to a number, whatever it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Add(f64),
    Times(f64),
}

impl Op {
    pub fn of(self, x: f64) -> f64 {
        match self {
            Self::Add(by) => x + by,
            Self::Times(by) => x * by,
        }
    }
}

/// What a text means.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Typed {
    To(f64),
    By(Op),
}

/// Reads `text`, whose unit may be behind it. A `-` in front makes a
/// negative number, unless `differ`: of several numbers that aren't the same
/// each gets smaller. `=-5` is always the number.
///
/// # Errors
/// Says in a few words what is wrong with it.
pub fn read(text: &str, unit: &str, differ: bool) -> Result<Typed, String> {
    let text = text.trim();
    let text = text.strip_suffix(unit).unwrap_or(text).trim_end();
    if text.is_empty() {
        return Err("Type a number".into());
    }
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let first = chars[0];
    let rest = |from: usize| whole(&chars[from..]);
    let typed = match first {
        '=' => Typed::To(rest(1)?),
        '+' => Typed::By(Op::Add(rest(1)?)),
        '-' | '−' if differ => Typed::By(Op::Add(rest(0)?)),
        '*' | '×' => Typed::By(Op::Times(rest(1)?)),
        '/' | '÷' => {
            let by = rest(1)?;
            if by == 0.0 {
                return Err("Can't divide by zero".into());
            }
            Typed::By(Op::Times(1.0 / by))
        }
        _ => Typed::To(rest(0)?),
    };
    Ok(typed)
}

/// Reads all of `chars` as one sum.
fn whole(chars: &[char]) -> Result<f64, String> {
    let mut sum = Sum { chars, at: 0, depth: 0 };
    let result = sum.sum()?;
    match sum.peek() {
        None if result.is_finite() => Ok(result),
        None => Err("Can't divide by zero".into()),
        Some(c) => Err(format!("“{c}” doesn't belong here")),
    }
}

struct Sum<'a> {
    chars: &'a [char],
    at: usize,
    depth: usize,
}

impl Sum<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn take(&mut self, any: &[char]) -> Option<char> {
        let c = self.peek().filter(|c| any.contains(c))?;
        self.at += 1;
        Some(c)
    }

    fn sum(&mut self) -> Result<f64, String> {
        let mut total = self.product()?;
        while let Some(sign) = self.take(&['+', '-', '−']) {
            let next = self.product()?;
            total += if sign == '+' { next } else { -next };
        }
        Ok(total)
    }

    fn product(&mut self) -> Result<f64, String> {
        let mut total = self.part()?;
        while let Some(sign) = self.take(&['*', '×', '/', '÷']) {
            let next = self.part()?;
            total = if matches!(sign, '*' | '×') {
                total * next
            } else {
                total / next
            };
        }
        Ok(total)
    }

    fn part(&mut self) -> Result<f64, String> {
        if self.depth > 50 {
            return Err("Too many brackets".into());
        }
        if let Some(sign) = self.take(&['-', '−', '+']) {
            self.depth += 1;
            let part = self.part();
            self.depth -= 1;
            return Ok(if sign == '+' { part? } else { -part? });
        }
        if self.take(&['(']).is_some() {
            self.depth += 1;
            let inside = self.sum()?;
            self.depth -= 1;
            return match self.take(&[')']) {
                Some(_) => Ok(inside),
                None => Err("A “)” is missing".into()),
            };
        }
        let start = self.at;
        while let Some(c) = self.peek() {
            // 1e-3: the sign belongs to the number.
            let exponent = |c: char| matches!(c, 'e' | 'E');
            let signed = matches!(c, '-' | '+') && self.at > start && exponent(self.chars[self.at - 1]);
            if !(c.is_ascii_digit() || matches!(c, '.' | ',') || signed || (exponent(c) && self.at > start)) {
                break;
            }
            self.at += 1;
        }
        let digits: String = self.chars[start..self.at].iter().collect();
        if digits.is_empty() {
            return Err(match self.peek() {
                Some(c) => format!("“{c}” is not a number"),
                None => "Something is missing at the end".into(),
            });
        }
        // Many keyboards have a comma where others have the point.
        digits
            .replace(',', ".")
            .parse()
            .map_err(|_| format!("“{digits}” is not a number"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(text: &str) -> Result<Typed, String> {
        read(text, "m/s", false)
    }

    #[test]
    fn sums_come_out_right() {
        for (text, value) in [
            ("3*2", 6.0),
            ("10/4", 2.5),
            ("1 + 2*3", 7.0),
            ("(1+2)*-3", -9.0),
            ("-4", -4.0),
            ("1,5", 1.5),
            ("1e-3", 0.001),
            ("4.5 m/s", 4.5),
            ("=-5", -5.0),
            (".5", 0.5),
        ] {
            assert_eq!(to(text), Ok(Typed::To(value)), "{text}");
        }
    }

    #[test]
    fn a_sign_in_front_changes_what_is_there() {
        assert_eq!(to("+1"), Ok(Typed::By(Op::Add(1.0))));
        assert_eq!(to("*2"), Ok(Typed::By(Op::Times(2.0))));
        assert_eq!(to("/ 4"), Ok(Typed::By(Op::Times(0.25))));
        assert_eq!(read("-1", "", true), Ok(Typed::By(Op::Add(-1.0))));
    }

    #[test]
    fn what_is_wrong_is_said() {
        for text in ["", "3*", "1/0", "/0", "two", "(1+2", "1 2.3.4", "5px"] {
            assert!(to(text).is_err(), "{text}");
        }
        assert!(to(&"(".repeat(5000)).is_err());
        assert!(to(&"-".repeat(5000)).is_err());
    }
}
