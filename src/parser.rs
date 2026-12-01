use std::fmt;

use crate::ast::{
    BinaryOp, Expr, FunctionDef, Item, Param, ParamType, Program, RuleClause, RuleDef, ShapeDim,
    Stmt, Target, TestDef, UnaryOp,
};
use crate::lexer::{Token, TokenKind};

/// Plain-English error when Setu tokens don't match valid grammar.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub message: String,
    pub line: usize,
    pub col: usize,
    pub hint: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Grammar Error on line {}, column {}:\n  {}\n  Fix: {}",
            self.line, self.col, self.message, self.hint
        )
    }
}

/// Turns a stream of `Token`s into Setu's Abstract Syntax Tree (`Program`).
pub fn parse(tokens: &[Token]) -> Result<Program, ParseError> {
    Parser::new(tokens).parse_program()
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> &'a Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().expect("tokens always ends with Eof"))
    }

    fn peek_next(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos + 1)
    }

    fn advance(&mut self) -> &'a Token {
        let tok = self.peek();
        if tok.kind != TokenKind::Eof {
            self.pos += 1;
        }
        tok
    }

    fn at(&self, kind: &TokenKind) -> bool {
        &self.peek().kind == kind
    }

    fn skip_newlines(&mut self) {
        while self.at(&TokenKind::Newline) {
            self.advance();
        }
    }

    fn expect(&mut self, expected: TokenKind, message: &str, hint: &str) -> Result<&Token, ParseError> {
        if self.peek().kind == expected {
            Ok(self.advance())
        } else {
            let tok = self.peek();
            Err(ParseError {
                message: format!("{message} (found {:?})", tok.kind),
                line: tok.line,
                col: tok.col,
                hint: hint.to_string(),
            })
        }
    }

    fn expect_ident(&mut self, what: &str) -> Result<String, ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(name) => {
                self.advance();
                Ok(name)
            }
            _ => Err(ParseError {
                message: format!("Expected {what}, found {:?}.", tok.kind),
                line: tok.line,
                col: tok.col,
                hint: format!("Write a valid name for {what} (letters, numbers, underscores)."),
            }),
        }
    }

    fn expect_line_end(&mut self) -> Result<(), ParseError> {
        match self.peek().kind {
            TokenKind::Newline => {
                self.advance();
                Ok(())
            }
            TokenKind::Eof | TokenKind::Dedent => Ok(()),
            _ => {
                let tok = self.peek();
                Err(ParseError {
                    message: format!("Unexpected extra token {:?} at end of line.", tok.kind),
                    line: tok.line,
                    col: tok.col,
                    hint: "Start a new line for the next instruction.".to_string(),
                })
            }
        }
    }

    fn parse_program(&mut self) -> Result<Program, ParseError> {
        let mut items = Vec::new();
        self.skip_newlines();

        while !self.at(&TokenKind::Eof) {
            items.push(self.parse_top_level()?);
            self.skip_newlines();
        }

        Ok(Program { items })
    }

    fn parse_top_level(&mut self) -> Result<Item, ParseError> {
        match &self.peek().kind {
            TokenKind::Allow => self.parse_allow(),
            TokenKind::Use => self.parse_use(),
            TokenKind::Test => self.parse_test().map(Item::Test),
            TokenKind::Rule => self.parse_rule().map(Item::Rule),
            TokenKind::On => {
                let target = self.parse_on_target()?;
                self.parse_function(Some(target)).map(Item::Function)
            }
            TokenKind::To => self.parse_function(None).map(Item::Function),
            _ => self.parse_stmt().map(Item::Stmt),
        }
    }

    fn parse_use(&mut self) -> Result<Item, ParseError> {
        let tok = self.peek().clone();
        self.advance(); // 'use'
        let path = match self.peek().kind.clone() {
            TokenKind::Text(s) => {
                self.advance();
                s
            }
            TokenKind::Ident(name) => {
                self.advance();
                format!("{name}.setu")
            }
            other => {
                let t = self.peek();
                return Err(ParseError {
                    message: format!("Expected module name or file path after 'use', found {other:?}."),
                    line: t.line,
                    col: t.col,
                    hint: "Write e.g. use math_utils or use \"lib/math.setu\"".to_string(),
                });
            }
        };
        self.expect_line_end()?;
        Ok(Item::Use {
            path,
            line: tok.line,
        })
    }

    fn parse_test(&mut self) -> Result<TestDef, ParseError> {
        let tok = self.peek().clone();
        self.advance(); // 'test'
        let name = match self.peek().kind.clone() {
            TokenKind::Text(s) => {
                self.advance();
                s
            }
            _ => {
                let t = self.peek();
                return Err(ParseError {
                    message: format!("Expected quoted test name after 'test', found {:?}.", t.kind),
                    line: t.line,
                    col: t.col,
                    hint: "Write tests like: test \"adds numbers\":" .to_string(),
                });
            }
        };
        self.expect(
            TokenKind::Colon,
            "Expected ':' after test name",
            "End the test line with ':' and indent the test steps underneath.",
        )?;
        let body = self.parse_block("test block")?;
        Ok(TestDef {
            name,
            body,
            line: tok.line,
        })
    }

    fn parse_allow(&mut self) -> Result<Item, ParseError> {
        let line = self.peek().line;
        self.advance(); // 'allow'

        let mut capabilities = Vec::new();
        capabilities.push(self.expect_ident("capability name (like console or motors)")?);
        while self.at(&TokenKind::Comma) {
            self.advance();
            capabilities.push(self.expect_ident("capability name")?);
        }
        self.expect_line_end()?;

        Ok(Item::Allow { capabilities, line })
    }

    fn parse_rule(&mut self) -> Result<RuleDef, ParseError> {
        let line = self.peek().line;
        self.advance(); // 'rule'
        let name = self.expect_ident("rule name")?;
        self.expect(
            TokenKind::Colon,
            "Expected ':' after rule name",
            "End the rule header with ':' and indent the rules underneath.",
        )?;
        self.expect_line_end()?;
        self.skip_newlines();
        self.expect(
            TokenKind::Indent,
            "Expected indented rules inside 'rule' block",
            "Indent lines under 'rule' by 4 spaces (e.g. '    must speed <= 2 mps').",
        )?;

        let mut clauses = Vec::new();
        while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
            self.skip_newlines();
            if self.at(&TokenKind::Dedent) || self.at(&TokenKind::Eof) {
                break;
            }
            clauses.push(self.parse_rule_clause()?);
            self.skip_newlines();
        }

        if self.at(&TokenKind::Dedent) {
            self.advance();
        }

        Ok(RuleDef {
            name,
            clauses,
            line,
        })
    }

    fn parse_rule_clause(&mut self) -> Result<RuleClause, ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Must => {
                self.advance();
                let expr = self.parse_expr()?;
                self.expect_line_end()?;
                Ok(RuleClause::Must {
                    expr,
                    line: tok.line,
                })
            }
            TokenKind::No => {
                self.advance();
                let capability = self.expect_ident("forbidden capability (like net or disk)")?;
                self.expect_line_end()?;
                Ok(RuleClause::No {
                    capability,
                    line: tok.line,
                })
            }
            _ => Err(ParseError {
                message: format!("Expected 'must' or 'no' inside rule block, found {:?}.", tok.kind),
                line: tok.line,
                col: tok.col,
                hint: "Inside a rule block, write lines starting with 'must ...' or 'no ...'.".to_string(),
            }),
        }
    }

    fn parse_on_target(&mut self) -> Result<Target, ParseError> {
        self.advance(); // 'on'
        let name = self.expect_ident("hardware target (robot, gpu, cloud, or edge)")?;
        self.expect_line_end()?;
        self.skip_newlines();

        let target = match name.as_str() {
            "robot" => Target::Robot,
            "gpu" => Target::Gpu,
            "cloud" => Target::Cloud,
            "edge" => Target::Edge,
            _ => Target::Custom(name),
        };
        Ok(target)
    }

    fn parse_function(&mut self, target: Option<Target>) -> Result<FunctionDef, ParseError> {
        let tok = self.peek().clone();
        self.expect(
            TokenKind::To,
            "Expected 'to' to define a function",
            "Write a function like: to move_arm(speed mps):",
        )?;
        let name = self.expect_ident("function name")?;
        self.expect(
            TokenKind::LParen,
            "Expected '(' after function name",
            "Add parentheses after the function name, like 'to greet():'.",
        )?;

        let mut params = Vec::new();
        while !self.at(&TokenKind::RParen) {
            params.push(self.parse_param()?);
            if self.at(&TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(
            TokenKind::RParen,
            "Expected ')' after function parameters",
            "Close the parameter list with ')'.",
        )?;

        let mut under_rules = Vec::new();
        let mut is_fast = false;
        let mut is_pure = false;

        while !self.at(&TokenKind::Colon) {
            match &self.peek().kind {
                TokenKind::Under => {
                    self.advance();
                    under_rules.push(self.expect_ident("rule name after 'under'")?);
                }
                TokenKind::Fast => {
                    self.advance();
                    is_fast = true;
                }
                TokenKind::Pure => {
                    self.advance();
                    is_pure = true;
                }
                TokenKind::Comma => {
                    self.advance();
                }
                other => {
                    let t = self.peek();
                    return Err(ParseError {
                        message: format!("Unexpected modifier {other:?} in function header."),
                        line: t.line,
                        col: t.col,
                        hint: "Allowed modifiers before ':' are 'under <rule>', 'fast', or 'pure'.".to_string(),
                    });
                }
            }
        }

        self.expect(TokenKind::Colon, "Expected ':' after function header", "End the function line with ':'.")?;
        let body = self.parse_block("function body")?;

        Ok(FunctionDef {
            name,
            target,
            params,
            under_rules,
            is_fast,
            is_pure,
            body,
            line: tok.line,
        })
    }

    fn parse_param(&mut self) -> Result<Param, ParseError> {
        let name = self.expect_ident("parameter name")?;
        let param_type = match &self.peek().kind {
            TokenKind::Num => {
                self.advance();
                ParamType::Num
            }
            TokenKind::TextType => {
                self.advance();
                ParamType::Text
            }
            TokenKind::BoolType => {
                self.advance();
                ParamType::Bool
            }
            TokenKind::Ident(unit) => {
                let u = unit.clone();
                self.advance();
                ParamType::Unit(u)
            }
            TokenKind::LBracket => {
                self.advance();
                let mut dims = Vec::new();
                while !self.at(&TokenKind::RBracket) {
                    let t = self.peek().clone();
                    match t.kind {
                        TokenKind::Int(n) => {
                            self.advance();
                            dims.push(ShapeDim::Fixed(n));
                        }
                        TokenKind::Ident(sym) => {
                            self.advance();
                            dims.push(ShapeDim::Symbolic(sym));
                        }
                        _ => {
                            return Err(ParseError {
                                message: format!("Expected tensor dimension size or name, found {:?}.", t.kind),
                                line: t.line,
                                col: t.col,
                                hint: "Write tensor shapes like [128, 64] or [batch, 128].".to_string(),
                            });
                        }
                    }
                    if self.at(&TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(
                    TokenKind::RBracket,
                    "Expected ']' after tensor shape",
                    "Close the tensor shape with ']'.",
                )?;
                ParamType::Tensor(dims)
            }
            _ => ParamType::Any,
        };

        let default = if self.at(&TokenKind::Assign) {
            self.advance();
            Some(self.parse_expr()?)
        } else {
            None
        };

        Ok(Param {
            name,
            param_type,
            default,
        })
    }

    fn parse_block(&mut self, context: &str) -> Result<Vec<Stmt>, ParseError> {
        self.expect_line_end()?;
        self.skip_newlines();
        self.expect(
            TokenKind::Indent,
            &format!("Expected an indented block for {context}"),
            "Indent the lines inside this block by 4 spaces.",
        )?;

        let mut stmts = Vec::new();
        while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
            self.skip_newlines();
            if self.at(&TokenKind::Dedent) || self.at(&TokenKind::Eof) {
                break;
            }
            stmts.push(self.parse_stmt()?);
            self.skip_newlines();
        }

        if self.at(&TokenKind::Dedent) {
            self.advance();
        }

        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Say => {
                self.advance();
                let expr = self.parse_expr()?;
                self.expect_line_end()?;
                Ok(Stmt::Say {
                    expr,
                    line: tok.line,
                })
            }
            TokenKind::Stop => {
                self.advance();
                let expr = self.parse_expr()?;
                self.expect_line_end()?;
                Ok(Stmt::Stop {
                    expr,
                    line: tok.line,
                })
            }
            TokenKind::Give => {
                self.advance();
                let expr = if matches!(
                    self.peek().kind,
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                ) {
                    None
                } else {
                    Some(self.parse_expr()?)
                };
                self.expect_line_end()?;
                Ok(Stmt::Give {
                    expr,
                    line: tok.line,
                })
            }
            TokenKind::If => self.parse_if(),
            TokenKind::While => {
                self.advance();
                let cond = self.parse_expr()?;
                self.expect(TokenKind::Colon, "Expected ':' after while condition", "Add ':' at the end of the 'while' line.")?;
                let body = self.parse_block("while loop")?;
                Ok(Stmt::While {
                    cond,
                    body,
                    line: tok.line,
                })
            }
            TokenKind::For => {
                self.advance();
                let var = self.expect_ident("loop variable name")?;
                self.expect(TokenKind::In, "Expected 'in' in for loop", "Write loops like: for item in items:")?;
                let iter = self.parse_expr()?;
                self.expect(TokenKind::Colon, "Expected ':' after for loop", "Add ':' at the end of the 'for' line.")?;
                let body = self.parse_block("for loop")?;
                Ok(Stmt::For {
                    var,
                    iter,
                    body,
                    line: tok.line,
                })
            }
            TokenKind::Repeat => {
                self.advance();
                let count = self.parse_expr()?;
                if self.at(&TokenKind::Times) {
                    self.advance();
                }
                self.expect(TokenKind::Colon, "Expected ':' after repeat count", "Write repeat loops like: repeat 5 times:")?;
                let body = self.parse_block("repeat loop")?;
                Ok(Stmt::Repeat {
                    count,
                    body,
                    line: tok.line,
                })
            }
            TokenKind::Goal => self.parse_goal(),
            TokenKind::Must => {
                self.advance();
                let expr = self.parse_expr()?;
                self.expect_line_end()?;
                Ok(Stmt::Must {
                    expr,
                    line: tok.line,
                })
            }
            TokenKind::Ident(ref name)
                if self.peek_next().is_some_and(|t| t.kind == TokenKind::Assign) =>
            {
                let var_name = name.clone();
                self.advance(); // ident
                self.advance(); // '='
                let value = self.parse_expr()?;
                self.expect_line_end()?;
                Ok(Stmt::Assign {
                    name: var_name,
                    value,
                    line: tok.line,
                })
            }
            _ => {
                let expr = self.parse_expr()?;
                if self.at(&TokenKind::Assign) {
                    if let Expr::Index { object, index } = expr
                        && let Expr::Ident(obj_name) = *object
                    {
                        self.advance(); // '='
                        let value = self.parse_expr()?;
                        self.expect_line_end()?;
                        return Ok(Stmt::IndexAssign {
                            object: obj_name,
                            index: *index,
                            value,
                            line: tok.line,
                        });
                    }
                    let t = self.peek();
                    return Err(ParseError {
                        message: "Invalid assignment target before '='.".to_string(),
                        line: t.line,
                        col: t.col,
                        hint: "Assign to a variable (x = 1) or index (scores[\"alice\"] = 95).".to_string(),
                    });
                }
                self.expect_line_end()?;
                Ok(Stmt::Expr {
                    expr,
                    line: tok.line,
                })
            }
        }
    }

    fn parse_if(&mut self) -> Result<Stmt, ParseError> {
        let line = self.peek().line;
        self.advance(); // 'if'
        let cond = self.parse_expr()?;
        self.expect(TokenKind::Colon, "Expected ':' after if condition", "Add ':' at the end of the 'if' line.")?;
        let first_body = self.parse_block("if branch")?;

        let mut branches = vec![(cond, first_body)];
        self.skip_newlines();

        while self.at(&TokenKind::Elif) {
            self.advance();
            let elif_cond = self.parse_expr()?;
            self.expect(TokenKind::Colon, "Expected ':' after elif condition", "Add ':' at the end of the 'elif' line.")?;
            let elif_body = self.parse_block("elif branch")?;
            branches.push((elif_cond, elif_body));
            self.skip_newlines();
        }

        let else_body = if self.at(&TokenKind::Else) {
            self.advance();
            self.expect(TokenKind::Colon, "Expected ':' after else", "Write 'else:' on its own line.")?;
            Some(self.parse_block("else branch")?)
        } else {
            None
        };

        Ok(Stmt::If {
            branches,
            else_body,
            line,
        })
    }

    fn parse_goal(&mut self) -> Result<Stmt, ParseError> {
        let tok = self.peek().clone();
        self.advance(); // 'goal'
        let description = match self.peek().kind.clone() {
            TokenKind::Text(s) => {
                self.advance();
                s
            }
            _ => {
                let t = self.peek();
                return Err(ParseError {
                    message: format!("Expected quoted goal description, found {:?}.", t.kind),
                    line: t.line,
                    col: t.col,
                    hint: "Write your goal in quotes, e.g. goal \"Sort tasks fastest\".".to_string(),
                });
            }
        };

        let mut clauses = Vec::new();
        if self.at(&TokenKind::Colon) {
            self.advance();
            self.expect_line_end()?;
            self.skip_newlines();
            self.expect(
                TokenKind::Indent,
                "Expected indented rules inside 'goal' block",
                "Indent 'must ...' lines under your goal by 4 spaces.",
            )?;
            while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
                self.skip_newlines();
                if self.at(&TokenKind::Dedent) || self.at(&TokenKind::Eof) {
                    break;
                }
                clauses.push(self.parse_rule_clause()?);
                self.skip_newlines();
            }
            if self.at(&TokenKind::Dedent) {
                self.advance();
            }
        } else {
            self.expect_line_end()?;
        }

        Ok(Stmt::Goal {
            description,
            clauses,
            line: tok.line,
        })
    }

    // --- Expression precedence climbing ---

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_and()?;
        while self.at(&TokenKind::Or) {
            self.advance();
            let right = self.parse_and()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinaryOp::Or,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_not()?;
        while self.at(&TokenKind::And) {
            self.advance();
            let right = self.parse_not()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinaryOp::And,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> Result<Expr, ParseError> {
        if self.at(&TokenKind::Not) {
            self.advance();
            let expr = self.parse_not()?;
            return Ok(Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(expr),
            });
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_additive()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Eq => BinaryOp::Eq,
                TokenKind::NotEq => BinaryOp::NotEq,
                TokenKind::Lt => BinaryOp::Lt,
                TokenKind::LtEq => BinaryOp::LtEq,
                TokenKind::Gt => BinaryOp::Gt,
                TokenKind::GtEq => BinaryOp::GtEq,
                _ => break,
            };
            self.advance();
            let right = self.parse_additive()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_additive(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_multiplicative()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.advance();
            let right = self.parse_multiplicative()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                TokenKind::Percent => BinaryOp::Mod,
                TokenKind::DotMul => BinaryOp::DotMul,
                _ => break,
            };
            self.advance();
            let right = self.parse_unary()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        if self.at(&TokenKind::Minus) {
            self.advance();
            let expr = self.parse_unary()?;
            return Ok(Expr::Unary {
                op: UnaryOp::Neg,
                expr: Box::new(expr),
            });
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek().kind {
                TokenKind::LParen => {
                    self.advance();
                    let mut args = Vec::new();
                    while !self.at(&TokenKind::RParen) {
                        args.push(self.parse_expr()?);
                        if self.at(&TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(TokenKind::RParen, "Expected ')' after arguments", "Close function call with ')'.")?;
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        args,
                    };
                }
                TokenKind::Dot => {
                    self.advance();
                    let name = self.expect_ident("field or method name after '.'")?;
                    expr = Expr::Field {
                        object: Box::new(expr),
                        name,
                    };
                }
                TokenKind::LBracket => {
                    self.advance();
                    let index = self.parse_expr()?;
                    self.expect(TokenKind::RBracket, "Expected ']' after index", "Close indexing with ']'.")?;
                    expr = Expr::Index {
                        object: Box::new(expr),
                        index: Box::new(index),
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Int(n) => {
                self.advance();
                if let TokenKind::Ident(unit) = &self.peek().kind {
                    let u = unit.clone();
                    self.advance();
                    Ok(Expr::UnitNumber {
                        value: n as f64,
                        unit: u,
                    })
                } else {
                    Ok(Expr::Int(n))
                }
            }
            TokenKind::Float(f) => {
                self.advance();
                if let TokenKind::Ident(unit) = &self.peek().kind {
                    let u = unit.clone();
                    self.advance();
                    Ok(Expr::UnitNumber { value: f, unit: u })
                } else {
                    Ok(Expr::Float(f))
                }
            }
            TokenKind::Text(s) => {
                self.advance();
                Ok(Expr::Text(s))
            }
            TokenKind::True => {
                self.advance();
                Ok(Expr::Bool(true))
            }
            TokenKind::False => {
                self.advance();
                Ok(Expr::Bool(false))
            }
            TokenKind::Ident(name) => {
                self.advance();
                Ok(Expr::Ident(name))
            }
            TokenKind::LParen => {
                self.advance();
                let inner = self.parse_expr()?;
                self.expect(TokenKind::RParen, "Expected ')'", "Close the grouped expression with ')'.")?;
                Ok(inner)
            }
            TokenKind::LBracket => {
                self.advance();
                if self.at(&TokenKind::RBracket) {
                    self.advance();
                    return Ok(Expr::List(Vec::new()));
                }
                let first = self.parse_expr()?;
                if self.at(&TokenKind::For) {
                    self.advance(); // 'for'
                    let var = self.expect_ident("loop variable in list comprehension")?;
                    self.expect(
                        TokenKind::In,
                        "Expected 'in' in list comprehension",
                        "Write comprehensions like: [x * 2 for x in nums]",
                    )?;
                    let iter = self.parse_expr()?;
                    let cond = if self.at(&TokenKind::If) {
                        self.advance();
                        Some(Box::new(self.parse_expr()?))
                    } else {
                        None
                    };
                    self.expect(
                        TokenKind::RBracket,
                        "Expected ']' after list comprehension",
                        "Close the list comprehension with ']'.",
                    )?;
                    return Ok(Expr::ListComp {
                        expr: Box::new(first),
                        var,
                        iter: Box::new(iter),
                        cond,
                    });
                }

                let mut items = vec![first];
                while self.at(&TokenKind::Comma) {
                    self.advance();
                    if self.at(&TokenKind::RBracket) {
                        break;
                    }
                    items.push(self.parse_expr()?);
                }
                self.expect(TokenKind::RBracket, "Expected ']'", "Close the list with ']'.")?;
                Ok(Expr::List(items))
            }
            TokenKind::LBrace => {
                self.advance();
                let mut entries = Vec::new();
                while !self.at(&TokenKind::RBrace) {
                    let key = self.parse_expr()?;
                    self.expect(
                        TokenKind::Colon,
                        "Expected ':' after dictionary key",
                        "Write dictionary entries like: {\"alice\": 95, \"bob\": 88}",
                    )?;
                    let val = self.parse_expr()?;
                    entries.push((key, val));
                    if self.at(&TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(TokenKind::RBrace, "Expected '}'", "Close the dictionary with '}'.")?;
                Ok(Expr::Dict(entries))
            }
            _ => Err(ParseError {
                message: format!("Expected a value or expression, found {:?}.", tok.kind),
                line: tok.line,
                col: tok.col,
                hint: "Put a number, text in quotes, variable name, or list here.".to_string(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    fn parse_src(src: &str) -> Program {
        let tokens = tokenize(src).expect("lex should succeed");
        parse(&tokens).expect("parse should succeed")
    }

    #[test]
    fn parses_hello_example() {
        let src = include_str!("../examples/hello.setu");
        let prog = parse_src(src);
        assert_eq!(prog.items.len(), 4);
        assert!(matches!(prog.items[0], Item::Allow { .. }));
        assert!(matches!(prog.items[1], Item::Rule(_)));
        assert!(matches!(
            prog.items[2],
            Item::Function(FunctionDef {
                target: Some(Target::Robot),
                is_fast: true,
                ..
            })
        ));
        assert!(matches!(
            prog.items[3],
            Item::Function(FunctionDef {
                target: Some(Target::Gpu),
                ..
            })
        ));
    }

    #[test]
    fn respects_math_precedence() {
        let prog = parse_src("x = 1 + 2 * 3\n");
        let Item::Stmt(Stmt::Assign { value, .. }) = &prog.items[0] else {
            panic!("expected assign");
        };
        assert_eq!(
            value,
            &Expr::Binary {
                left: Box::new(Expr::Int(1)),
                op: BinaryOp::Add,
                right: Box::new(Expr::Binary {
                    left: Box::new(Expr::Int(2)),
                    op: BinaryOp::Mul,
                    right: Box::new(Expr::Int(3)),
                }),
            }
        );
    }

    #[test]
    fn parses_goal_and_repeat_blocks() {
        let src = "\
goal \"Sort tasks fast\":
    must output.length == tasks.length

repeat 3 times:
    say \"Working\"
";
        let prog = parse_src(src);
        assert_eq!(prog.items.len(), 2);
        assert!(matches!(prog.items[0], Item::Stmt(Stmt::Goal { .. })));
        assert!(matches!(prog.items[1], Item::Stmt(Stmt::Repeat { .. })));
    }

    #[test]
    fn reports_friendly_error_for_missing_colon() {
        let tokens = tokenize("if speed > 2 mps\n    say \"hi\"\n").unwrap();
        let err = parse(&tokens).unwrap_err();
        assert_eq!(err.line, 1);
        assert!(err.message.contains("Expected ':'"));
    }

    #[test]
    fn parses_use_and_test_blocks() {
        let src = "\
use math_helpers

test \"basic addition\":
    must 2 + 2 == 4
";
        let prog = parse_src(src);
        assert_eq!(prog.items.len(), 2);
        assert!(matches!(prog.items[0], Item::Use { .. }));
        assert!(matches!(prog.items[1], Item::Test(_)));
    }
}
