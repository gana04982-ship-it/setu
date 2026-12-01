/// Complete parsed Setu program (the output of Step 3: Parser).
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub items: Vec<Item>,
}

/// Top-level building blocks of a `.setu` file.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Allow {
        capabilities: Vec<String>,
        line: usize,
    },
    Use {
        path: String,
        line: usize,
    },
    Rule(RuleDef),
    Function(FunctionDef),
    Test(TestDef),
    Stmt(Stmt),
}

/// Built-in unit test block (`test "name": ...`).
#[derive(Debug, Clone, PartialEq)]
pub struct TestDef {
    pub name: String,
    pub body: Vec<Stmt>,
    pub line: usize,
}

/// Safety & alignment law block (`rule safe_robot: ...`).
#[derive(Debug, Clone, PartialEq)]
pub struct RuleDef {
    pub name: String,
    pub clauses: Vec<RuleClause>,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RuleClause {
    Must { expr: Expr, line: usize },
    No { capability: String, line: usize },
}

/// Hardware placement tag (`on robot`, `on gpu`, `on cloud`, `on edge`).
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Robot,
    Gpu,
    Cloud,
    Edge,
    Custom(String),
}

/// Function definition (`to move_arm(target meters, speed mps) under safe_robot, fast:`).
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionDef {
    pub name: String,
    pub target: Option<Target>,
    pub params: Vec<Param>,
    pub under_rules: Vec<String>,
    pub is_fast: bool,
    pub is_pure: bool,
    pub body: Vec<Stmt>,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub param_type: ParamType,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParamType {
    Any,
    Num,
    Text,
    Bool,
    Unit(String),
    Tensor(Vec<ShapeDim>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ShapeDim {
    Fixed(i64),
    Symbolic(String),
}

/// Executable statements inside functions or scripts.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Assign {
        name: String,
        value: Expr,
        line: usize,
    },
    IndexAssign {
        object: String,
        index: Expr,
        value: Expr,
        line: usize,
    },
    Say {
        expr: Expr,
        line: usize,
    },
    Stop {
        expr: Expr,
        line: usize,
    },
    Give {
        expr: Option<Expr>,
        line: usize,
    },
    If {
        branches: Vec<(Expr, Vec<Stmt>)>,
        else_body: Option<Vec<Stmt>>,
        line: usize,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
        line: usize,
    },
    For {
        var: String,
        iter: Expr,
        body: Vec<Stmt>,
        line: usize,
    },
    Repeat {
        count: Expr,
        body: Vec<Stmt>,
        line: usize,
    },
    Goal {
        description: String,
        clauses: Vec<RuleClause>,
        line: usize,
    },
    Must {
        expr: Expr,
        line: usize,
    },
    Expr {
        expr: Expr,
        line: usize,
    },
}

/// Value-producing expressions.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Int(i64),
    Float(f64),
    UnitNumber {
        value: f64,
        unit: String,
    },
    Text(String),
    Bool(bool),
    Ident(String),
    List(Vec<Expr>),
    ListComp {
        expr: Box<Expr>,
        var: String,
        iter: Box<Expr>,
        cond: Option<Box<Expr>>,
    },
    Dict(Vec<(Expr, Expr)>),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        left: Box<Expr>,
        op: BinaryOp,
        right: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    Field {
        object: Box<Expr>,
        name: String,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    DotMul, // matrix / tensor dot multiply
    Eq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    And,
    Or,
}

/// Piece of a string literal after splitting out `{ident}` interpolation slots.
#[derive(Debug, Clone, PartialEq)]
pub enum TextPart {
    Literal(String),
    Var(String),
}

/// Splits `"Hi {name}!"` into `[Literal("Hi "), Var("name"), Literal("!")]`.
/// Only treats `{...}` as interpolation if the inside is a pure identifier (`[a-zA-Z_][a-zA-Z0-9_]*`),
/// so embedded CSS/JS braces like `"body{color:red}"` remain literal text.
pub fn split_interpolated_text(input: &str) -> Vec<TextPart> {
    let mut parts = Vec::new();
    let mut lit = String::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '{'
            && let Some(close_rel) = chars[i + 1..].iter().position(|&c| c == '}')
        {
            let inner: String = chars[i + 1..i + 1 + close_rel].iter().collect();
            let is_ident = !inner.is_empty()
                && inner
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if is_ident {
                if !lit.is_empty() {
                    parts.push(TextPart::Literal(std::mem::take(&mut lit)));
                }
                parts.push(TextPart::Var(inner));
                i += close_rel + 2;
                continue;
            }
        }
        lit.push(chars[i]);
        i += 1;
    }

    if !lit.is_empty() || parts.is_empty() {
        parts.push(TextPart::Literal(lit));
    }
    parts
}
