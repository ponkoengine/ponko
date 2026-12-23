//! Numbers typed in the middle of a drag: `2.5`, `-90`, `3*4`, and `1,0,2`
//! for several axes.

/// The numbers `text` stands for, one for each of up to `axes` axes. `None`
/// while it isn't finished: `3*`, `-`. With one axis a comma is a decimal
/// point, as many keyboards have it.
pub fn numbers(text: &str, axes: usize) -> Option<Vec<f32>> {
    if axes <= 1 {
        return Some(vec![number(&text.replace(',', "."))? as f32]);
    }
    text.split([',', ';'])
        .map(|part| number(part).map(|n| n as f32))
        .collect()
}

fn number(text: &str) -> Option<f64> {
    let text: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let mut at = 0;
    let value = sum(&text, &mut at)?;
    (at == text.len() && value.is_finite()).then_some(value)
}

fn sum(text: &[char], at: &mut usize) -> Option<f64> {
    let mut value = product(text, at)?;
    while let Some(sign @ ('+' | '-')) = text.get(*at) {
        *at += 1;
        let next = product(text, at)?;
        value += if *sign == '+' { next } else { -next };
    }
    Some(value)
}

fn product(text: &[char], at: &mut usize) -> Option<f64> {
    let mut value = one(text, at)?;
    while let Some(sign @ ('*' | '/')) = text.get(*at) {
        *at += 1;
        let next = one(text, at)?;
        value = if *sign == '*' { value * next } else { value / next };
    }
    Some(value)
}

fn one(text: &[char], at: &mut usize) -> Option<f64> {
    match text.get(*at)? {
        '-' => {
            *at += 1;
            Some(-one(text, at)?)
        }
        '+' => {
            *at += 1;
            one(text, at)
        }
        '(' => {
            *at += 1;
            let value = sum(text, at)?;
            // One that isn't closed yet counts as closed at the end.
            if text.get(*at) == Some(&')') {
                *at += 1;
            }
            Some(value)
        }
        _ => {
            let from = *at;
            while text.get(*at).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
                *at += 1;
            }
            text[from..*at].iter().collect::<String>().parse().ok()
        }
    }
}

/// Whether `c` can be part of a typed number.
pub fn is_part(c: char) -> bool {
    c.is_ascii_digit() || "+-*/.,;()".contains(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_worked_out_and_unfinished_ones_are_not_numbers_yet() {
        assert_eq!(numbers("2.5", 1), Some(vec![2.5]));
        assert_eq!(numbers("2,5", 1), Some(vec![2.5]));
        assert_eq!(numbers("-90", 1), Some(vec![-90.0]));
        assert_eq!(numbers("3*4", 3), Some(vec![12.0]));
        assert_eq!(numbers("1+2*(3-1)/4", 3), Some(vec![2.0]));
        assert_eq!(numbers(".5,-1;2", 3), Some(vec![0.5, -1.0, 2.0]));
        for unfinished in ["", "-", "3*", "1,", "2..5", "1/0", "4)"] {
            assert_eq!(numbers(unfinished, 2), None, "{unfinished}");
        }
    }
}
