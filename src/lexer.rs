use std::fmt;

/// Every kind of "word" or symbol that Extreme-Simple Setu understands.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // --- Structure & Indentation ---
    Newline,
    Indent,
    Dedent,
    Eof,

    // --- Literals & Names ---
    Int(i64),
    Float(f64),
    Text(String),
    Ident(String),

    // --- Extreme-Simple Core Keywords ---
    Allow,   // allow console, motors
    Use,     // use math_helpers
    Test,    // test "my test":
    Rule,    // rule safe_robot:
    Must,    // must speed <= 2 mps
    No,      // no net
    On,      // on robot / on gpu / on cloud
    To,      // to move_arm(...):
    Under,   // under safe_robot
    Pure,    // pure
    Fast,    // fast (realtime zero-GC guarantee)
    Goal,    // goal "Sort fast"
    Stop,    // stop "Error message"
    Say,     // say "Hello"
    Give,    // give result

    // --- Control Flow & Logic ---
    If,
    Elif,
    Else,
    While,
    For,
    In,
    Repeat,
    Times,
    And,
    Or,
    Not,
    True,
    False,

    // --- Simple Types & Tensor Math ---
    Num,     // num
    TextType,// text
    BoolType,// bool
    DotMul,  // dot (matrix / tensor multiply: A dot B)

    // --- Operators & Punctuation ---
    Plus,     // +
    Minus,    // -
    Star,     // *
    Slash,    // /
    Percent,  // %
    Assign,   // =
    Eq,       // ==
    NotEq,    // !=
    Lt,       // <
    LtEq,     // <=
    Gt,       // >
    GtEq,     // >=
    Colon,    // :
    Comma,    // ,
    Dot,      // .
    LParen,   // (
    RParen,   // )
    LBracket, // [
    RBracket, // ]
    LBrace,   // {
    RBrace,   // }
}

/// A single token together with its exact location in the source file.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
    pub col: usize,
}

/// Plain-English error returned when the lexer sees invalid text or indentation.
#[derive(Debug, Clone, PartialEq)]
pub struct LexError {
    pub message: String,
    pub line: usize,
    pub col: usize,
    pub hint: String,
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Error on line {}, column {}:\n  {}\n  Fix: {}",
            self.line, self.col, self.message, self.hint
        )
    }
}

/// Breaks raw `.setu` source code into a list of `Token`s.
pub fn tokenize(source: &str) -> Result<Vec<Token>, LexError> {
    Lexer::new(source).tokenize_all()
}

struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    col: usize,
    indent_stack: Vec<usize>,
    at_line_start: bool,
    bracket_depth: usize,
}

impl Lexer {
    fn new(source: &str) -> Self {
        Self {
            chars: source.chars().collect(),
            pos: 0,
            line: 1,
            col: 1,
            indent_stack: vec![0],
            at_line_start: true,
            bracket_depth: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_next(&self) -> Option<char> {
        self.chars.get(self.pos + 1).copied()
    }

    fn advance(&mut self) -> Option<char> {
        let ch = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(ch)
    }

    fn tokenize_all(&mut self) -> Result<Vec<Token>, LexError> {
        let mut tokens = Vec::new();

        while let Some(ch) = self.peek() {
            if self.at_line_start && self.bracket_depth == 0 {
                if self.handle_line_start(&mut tokens)? {
                    continue;
                }
                self.at_line_start = false;
                continue;
            }

            if ch == '\r' {
                self.advance();
                continue;
            }

            if ch == '\n' {
                let (line, col) = (self.line, self.col);
                self.advance();
                if self.bracket_depth == 0 {
                    if !matches!(tokens.last().map(|t| &t.kind), Some(TokenKind::Newline) | None) {
                        tokens.push(Token {
                            kind: TokenKind::Newline,
                            line,
                            col,
                        });
                    }
                    self.at_line_start = true;
                }
                continue;
            }

            if ch == ' ' {
                self.advance();
                continue;
            }

            if ch == '\t' {
                return Err(LexError {
                    message: "Found a tab character in your code.".to_string(),
                    line: self.line,
                    col: self.col,
                    hint: "Use spaces instead of tabs.".to_string(),
                });
            }

            if ch == '#' {
                while let Some(c) = self.peek() {
                    if c == '\n' {
                        break;
                    }
                    self.advance();
                }
                continue;
            }

            let (line, col) = (self.line, self.col);

            if ch == '"' {
                let text = self.read_string()?;
                tokens.push(Token {
                    kind: TokenKind::Text(text),
                    line,
                    col,
                });
                continue;
            }

            if ch.is_ascii_digit() {
                let num_kind = self.read_number()?;
                tokens.push(Token {
                    kind: num_kind,
                    line,
                    col,
                });
                continue;
            }

            if is_ident_start(ch) {
                let word = self.read_ident();
                let kind = keyword_or_ident(&word);
                tokens.push(Token { kind, line, col });
                continue;
            }

            let sym_kind = self.read_symbol()?;
            tokens.push(Token {
                kind: sym_kind,
                line,
                col,
            });
        }

        if !matches!(
            tokens.last().map(|t| &t.kind),
            Some(TokenKind::Newline | TokenKind::Dedent) | None
        ) {
            tokens.push(Token {
                kind: TokenKind::Newline,
                line: self.line,
                col: self.col,
            });
        }

        while self.indent_stack.len() > 1 {
            self.indent_stack.pop();
            tokens.push(Token {
                kind: TokenKind::Dedent,
                line: self.line,
                col: self.col,
            });
        }

        tokens.push(Token {
            kind: TokenKind::Eof,
            line: self.line,
            col: self.col,
        });

        Ok(tokens)
    }

    fn handle_line_start(&mut self, tokens: &mut Vec<Token>) -> Result<bool, LexError> {
        let mut spaces = 0usize;
        let line = self.line;

        while let Some(ch) = self.peek() {
            match ch {
                ' ' => {
                    spaces += 1;
                    self.advance();
                }
                '\t' => {
                    return Err(LexError {
                        message: "Tabs are not allowed for spacing in Setu.".to_string(),
                        line,
                        col: self.col,
                        hint: "Use 4 spaces to indent inside a block.".to_string(),
                    });
                }
                '\r' => {
                    self.advance();
                }
                '\n' => {
                    self.advance();
                    return Ok(true);
                }
                '#' => {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            self.advance();
                            break;
                        }
                        self.advance();
                    }
                    return Ok(true);
                }
                _ => break,
            }
        }

        if self.peek().is_none() {
            return Ok(true);
        }

        let current_indent = *self.indent_stack.last().unwrap_or(&0);
        if spaces > current_indent {
            self.indent_stack.push(spaces);
            tokens.push(Token {
                kind: TokenKind::Indent,
                line,
                col: 1,
            });
        } else if spaces < current_indent {
            while let Some(&top) = self.indent_stack.last() {
                if top > spaces {
                    self.indent_stack.pop();
                    tokens.push(Token {
                        kind: TokenKind::Dedent,
                        line,
                        col: 1,
                    });
                } else {
                    break;
                }
            }
            if *self.indent_stack.last().unwrap_or(&0) != spaces {
                return Err(LexError {
                    message: format!("Spacing of {spaces} spaces does not line up with earlier blocks."),
                    line,
                    col: 1,
                    hint: "Line up this line with an earlier block (usually 0, 4, or 8 spaces).".to_string(),
                });
            }
        }

        Ok(false)
    }

    fn read_string(&mut self) -> Result<String, LexError> {
        let (start_line, start_col) = (self.line, self.col);
        self.advance();
        let mut out = String::new();

        while let Some(ch) = self.peek() {
            if ch == '"' {
                self.advance();
                return Ok(out);
            }
            if ch == '\n' {
                return Err(LexError {
                    message: "Text quote was never closed.".to_string(),
                    line: start_line,
                    col: start_col,
                    hint: "Add a closing '\"' at the end of your text.".to_string(),
                });
            }
            if ch == '\\' {
                self.advance();
                match self.advance() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        return Err(LexError {
                            message: format!("Unknown escape '\\{other}' inside text."),
                            line: self.line,
                            col: self.col.saturating_sub(1),
                            hint: "Use \\n, \\t, \\\", or \\\\.".to_string(),
                        });
                    }
                    None => break,
                }
            } else {
                out.push(ch);
                self.advance();
            }
        }

        Err(LexError {
            message: "Text reached end of file without a closing quote.".to_string(),
            line: start_line,
            col: start_col,
            hint: "Add a closing '\"'.".to_string(),
        })
    }

    fn read_number(&mut self) -> Result<TokenKind, LexError> {
        let (start_line, start_col) = (self.line, self.col);
        let mut raw = String::new();
        let mut is_float = false;

        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() {
                raw.push(ch);
                self.advance();
            } else if ch == '_' {
                self.advance();
            } else if ch == '.' && !is_float {
                if self.peek_next().is_some_and(|n| n.is_ascii_digit()) {
                    is_float = true;
                    raw.push('.');
                    self.advance();
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        if is_float {
            raw.parse::<f64>()
                .map(TokenKind::Float)
                .map_err(|_| LexError {
                    message: format!("Invalid decimal number '{raw}'."),
                    line: start_line,
                    col: start_col,
                    hint: "Write decimals like 2.0 or 3.14.".to_string(),
                })
        } else {
            raw.parse::<i64>()
                .map(TokenKind::Int)
                .map_err(|_| LexError {
                    message: format!("Number '{raw}' is too big."),
                    line: start_line,
                    col: start_col,
                    hint: "Use a smaller whole number or a decimal.".to_string(),
                })
        }
    }

    fn read_ident(&mut self) -> String {
        let mut word = String::new();
        while let Some(ch) = self.peek() {
            if is_ident_continue(ch) {
                word.push(ch);
                self.advance();
            } else {
                break;
            }
        }
        word
    }

    fn read_symbol(&mut self) -> Result<TokenKind, LexError> {
        let (line, col) = (self.line, self.col);
        let ch = self.advance().expect("caller checked peek");

        let kind = match ch {
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            '%' => TokenKind::Percent,
            '=' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::Eq
                } else {
                    TokenKind::Assign
                }
            }
            '!' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::NotEq
                } else {
                    return Err(LexError {
                        message: "Found '!' by itself.".to_string(),
                        line,
                        col,
                        hint: "Write 'not' instead of '!', or '!=' for not-equal.".to_string(),
                    });
                }
            }
            '<' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::LtEq
                } else {
                    TokenKind::Lt
                }
            }
            '>' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::GtEq
                } else {
                    TokenKind::Gt
                }
            }
            ':' => TokenKind::Colon,
            ',' => TokenKind::Comma,
            '.' => TokenKind::Dot,
            '(' => {
                self.bracket_depth += 1;
                TokenKind::LParen
            }
            ')' => {
                self.bracket_depth = self.bracket_depth.saturating_sub(1);
                TokenKind::RParen
            }
            '[' => {
                self.bracket_depth += 1;
                TokenKind::LBracket
            }
            ']' => {
                self.bracket_depth = self.bracket_depth.saturating_sub(1);
                TokenKind::RBracket
            }
            '{' => {
                self.bracket_depth += 1;
                TokenKind::LBrace
            }
            '}' => {
                self.bracket_depth = self.bracket_depth.saturating_sub(1);
                TokenKind::RBrace
            }
            other => {
                return Err(LexError {
                    message: format!("Unknown symbol '{other}'."),
                    line,
                    col,
                    hint: "Remove this symbol or put it inside \"...\" text quotes.".to_string(),
                });
            }
        };

        Ok(kind)
    }
}

fn is_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

fn is_ident_continue(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn keyword_or_ident(word: &str) -> TokenKind {
    match word {
        "allow" => TokenKind::Allow,
        "use" => TokenKind::Use,
        "test" => TokenKind::Test,
        "rule" => TokenKind::Rule,
        "must" => TokenKind::Must,
        "no" => TokenKind::No,
        "on" => TokenKind::On,
        "to" => TokenKind::To,
        "under" => TokenKind::Under,
        "pure" => TokenKind::Pure,
        "fast" => TokenKind::Fast,
        "goal" => TokenKind::Goal,
        "stop" => TokenKind::Stop,
        "say" => TokenKind::Say,
        "give" => TokenKind::Give,
        "if" => TokenKind::If,
        "elif" => TokenKind::Elif,
        "else" => TokenKind::Else,
        "while" => TokenKind::While,
        "for" => TokenKind::For,
        "in" => TokenKind::In,
        "repeat" => TokenKind::Repeat,
        "times" => TokenKind::Times,
        "and" => TokenKind::And,
        "or" => TokenKind::Or,
        "not" => TokenKind::Not,
        "true" => TokenKind::True,
        "false" => TokenKind::False,
        "num" => TokenKind::Num,
        "text" => TokenKind::TextType,
        "bool" => TokenKind::BoolType,
        "dot" => TokenKind::DotMul,
        _ => TokenKind::Ident(word.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        tokenize(src)
            .expect("should lex cleanly")
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    #[test]
    fn lexes_simple_variables_and_units() {
        assert_eq!(
            kinds("speed = 2 mps\nsay \"Ready\""),
            vec![
                TokenKind::Ident("speed".into()),
                TokenKind::Assign,
                TokenKind::Int(2),
                TokenKind::Ident("mps".into()),
                TokenKind::Newline,
                TokenKind::Say,
                TokenKind::Text("Ready".into()),
                TokenKind::Newline,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn lexes_indentation_and_dedent() {
        let src = "\
if speed > 2 mps:
    stop \"Too fast\"
say \"Done\"
";
        assert_eq!(
            kinds(src),
            vec![
                TokenKind::If,
                TokenKind::Ident("speed".into()),
                TokenKind::Gt,
                TokenKind::Int(2),
                TokenKind::Ident("mps".into()),
                TokenKind::Colon,
                TokenKind::Newline,
                TokenKind::Indent,
                TokenKind::Stop,
                TokenKind::Text("Too fast".into()),
                TokenKind::Newline,
                TokenKind::Dedent,
                TokenKind::Say,
                TokenKind::Text("Done".into()),
                TokenKind::Newline,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn lexes_on_gpu_and_tensor_dot_math() {
        let src = "on gpu\nto predict(w [128, 64], x [32, 128]):\n    give x dot w\n";
        let out = kinds(src);
        assert!(out.contains(&TokenKind::On));
        assert!(out.contains(&TokenKind::To));
        assert!(out.contains(&TokenKind::DotMul));
        assert!(out.contains(&TokenKind::Give));
    }

    #[test]
    fn rejects_tabs_with_friendly_error() {
        let err = tokenize("if true:\n\tsay \"hi\"\n").unwrap_err();
        assert_eq!(err.line, 2);
        assert!(err.message.contains("Tabs are not allowed"));
    }
}
