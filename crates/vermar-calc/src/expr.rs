//! Evaluador de expresiones matemáticas: un parser de "descenso recursivo".
//!
//! Cada nivel de precedencia es una función que llama al siguiente nivel:
//! `suma -> producto -> potencia -> unario -> postfijo -> primario`.
//! Así `2 + 3 * 4` da 14 sin trucos.
//!
//! Admite: `+ - * / ^ ( )`, `%` como porcentaje (`15%` = 0,15), `!` factorial,
//! `x` como multiplicación, coma o punto decimal, y las funciones `sqrt`,
//! `raiz`, `abs`, `round`, `floor`, `ceil`, `ln`, `log`, `sin`, `cos`, `tan`.

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Num(f64),
    Ident(String),
    Op(char),
    LParen,
    RParen,
}

fn tokenize(input: &str) -> Option<Vec<Token>> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || ((c == '.' || c == ',') && next_is_digit(&chars, i)) {
            let start = i;
            let mut seen_sep = false;
            while i < chars.len() {
                let d = chars[i];
                if d.is_ascii_digit() {
                    i += 1;
                } else if (d == '.' || d == ',') && !seen_sep && next_is_digit(&chars, i) {
                    seen_sep = true;
                    i += 1;
                } else {
                    break;
                }
            }
            let text: String = chars[start..i]
                .iter()
                .map(|&d| if d == ',' { '.' } else { d })
                .collect();
            tokens.push(Token::Num(text.parse().ok()?));
        } else if c.is_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect::<String>().to_lowercase();
            // "x" entre números es multiplicación: "3 x 4".
            if word == "x" {
                tokens.push(Token::Op('*'));
            } else {
                tokens.push(Token::Ident(word));
            }
        } else {
            tokens.push(match c {
                '(' => Token::LParen,
                ')' => Token::RParen,
                '+' | '-' | '*' | '/' | '^' | '%' | '!' => Token::Op(c),
                '×' | '·' => Token::Op('*'),
                '÷' => Token::Op('/'),
                '−' => Token::Op('-'),
                _ => return None,
            });
            i += 1;
        }
    }
    Some(tokens)
}

fn next_is_digit(chars: &[char], i: usize) -> bool {
    chars.get(i + 1).is_some_and(|c| c.is_ascii_digit())
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let t = self.tokens.get(self.pos).cloned();
        self.pos += 1;
        t
    }

    fn eat_op(&mut self, op: char) -> bool {
        if self.peek() == Some(&Token::Op(op)) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    // suma := producto (('+' | '-') producto)*
    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        loop {
            if self.eat_op('+') {
                value += self.product()?;
            } else if self.eat_op('-') {
                value -= self.product()?;
            } else {
                return Some(value);
            }
        }
    }

    // producto := unario (('*' | '/') unario | unario_implícito)*
    fn product(&mut self) -> Option<f64> {
        let mut value = self.unary()?;
        loop {
            if self.eat_op('*') {
                value *= self.unary()?;
            } else if self.eat_op('/') {
                value /= self.unary()?;
            } else if matches!(self.peek(), Some(Token::LParen)) {
                // Multiplicación implícita: "2(3+1)".
                value *= self.unary()?;
            } else {
                return Some(value);
            }
        }
    }

    // unario := '-' unario | '+' unario | potencia
    // (el signo va por fuera de la potencia: -2^2 = -(2^2) = -4)
    fn unary(&mut self) -> Option<f64> {
        if self.eat_op('-') {
            Some(-self.unary()?)
        } else if self.eat_op('+') {
            self.unary()
        } else {
            self.power()
        }
    }

    // potencia := postfijo ('^' unario)?   (asocia a la derecha: 2^3^2 = 2^9)
    fn power(&mut self) -> Option<f64> {
        let base = self.postfix()?;
        if self.eat_op('^') {
            Some(base.powf(self.unary()?))
        } else {
            Some(base)
        }
    }

    // postfijo := primario ('%' | '!')*
    fn postfix(&mut self) -> Option<f64> {
        let mut value = self.primary()?;
        loop {
            if self.eat_op('%') {
                value /= 100.0;
            } else if self.eat_op('!') {
                value = factorial(value)?;
            } else {
                return Some(value);
            }
        }
    }

    // primario := número | constante | función '(' suma ')' | '(' suma ')'
    fn primary(&mut self) -> Option<f64> {
        match self.next()? {
            Token::Num(n) => Some(n),
            Token::LParen => {
                let v = self.sum()?;
                // Permite olvidar el ")" final mientras se escribe: "(2+3".
                if self.peek() == Some(&Token::RParen) {
                    self.pos += 1;
                }
                Some(v)
            }
            Token::Ident(name) => match name.as_str() {
                "pi" | "π" => Some(std::f64::consts::PI),
                "e" => Some(std::f64::consts::E),
                _ => {
                    let f = function(&name)?;
                    if self.peek() != Some(&Token::LParen) {
                        return None;
                    }
                    let arg = self.primary()?;
                    Some(f(arg))
                }
            },
            _ => None,
        }
    }
}

fn function(name: &str) -> Option<fn(f64) -> f64> {
    Some(match name {
        "sqrt" | "raiz" | "raíz" => f64::sqrt,
        "abs" => f64::abs,
        "round" | "redondear" => f64::round,
        "floor" => f64::floor,
        "ceil" => f64::ceil,
        "ln" => f64::ln,
        "log" => f64::log10,
        "sin" | "sen" => |x: f64| x.to_radians().sin(),
        "cos" => |x: f64| x.to_radians().cos(),
        "tan" => |x: f64| x.to_radians().tan(),
        _ => return None,
    })
}

fn factorial(n: f64) -> Option<f64> {
    if n < 0.0 || n.fract() != 0.0 || n > 170.0 {
        return None;
    }
    Some((1..=n as u64).map(|k| k as f64).product())
}

/// Evalúa `input`. Devuelve `None` si no es una expresión matemática válida.
pub fn eval(input: &str) -> Option<f64> {
    let tokens = tokenize(input)?;
    if tokens.is_empty() {
        return None;
    }
    let mut parser = Parser { tokens, pos: 0 };
    let value = parser.sum()?;
    // Si sobraron tokens, la entrada no era (solo) una expresión.
    if parser.pos != parser.tokens.len() || !value.is_finite() {
        return None;
    }
    Some(value)
}

/// ¿Vale la pena mostrar el resultado? Un número solo ("42") no es un cálculo.
pub fn looks_like_math(input: &str) -> bool {
    tokenize(input).is_some_and(|t| {
        t.iter()
            .any(|tok| matches!(tok, Token::Op(_) | Token::Ident(_) | Token::LParen))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(input: &str, expected: f64) {
        let got = eval(input).unwrap_or_else(|| panic!("no evaluó: {input}"));
        assert!(
            (got - expected).abs() < 1e-9,
            "{input} = {got}, se esperaba {expected}"
        );
    }

    #[test]
    fn precedencia() {
        approx("2 + 3 * 4", 14.0);
        approx("(2 + 3) * 4", 20.0);
        approx("2^3^2", 512.0);
        approx("-2^2", -4.0);
        approx("10 / 4", 2.5);
    }

    #[test]
    fn coma_decimal_y_extras() {
        approx("2,5 * 2", 5.0);
        approx("1.5 + 1,5", 3.0);
        approx("200 * 15%", 30.0);
        approx("5!", 120.0);
        approx("3 x 4", 12.0);
        approx("2(3+1)", 8.0);
        approx("sqrt(16) + pi - pi", 4.0);
        approx("(2+3", 5.0);
    }

    #[test]
    fn rechaza_texto_normal() {
        assert_eq!(eval("chrome"), None);
        assert_eq!(eval("2 +"), None);
        assert!(!looks_like_math("42"));
        assert!(looks_like_math("40+2"));
    }
}
