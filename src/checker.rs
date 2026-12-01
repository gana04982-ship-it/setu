use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::ast::{
    BinaryOp, Expr, FunctionDef, Item, ParamType, Program, RuleClause, RuleDef, ShapeDim, Stmt,
    Target, TextPart, UnaryOp, split_interpolated_text,
};

/// Inferred compile-time type of any Setu value.
#[derive(Debug, Clone, PartialEq)]
pub enum ValueType {
    Unknown,
    Num,
    Text,
    Bool,
    Unit(String),
    Tensor(Vec<ShapeDim>),
    List,
    Dict,
    Void,
}

impl fmt::Display for ValueType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValueType::Unknown => write!(f, "any"),
            ValueType::Num => write!(f, "num"),
            ValueType::Text => write!(f, "text"),
            ValueType::Bool => write!(f, "bool"),
            ValueType::Unit(u) => write!(f, "num ({u})"),
            ValueType::Tensor(dims) => {
                let parts: Vec<String> = dims
                    .iter()
                    .map(|d| match d {
                        ShapeDim::Fixed(n) => n.to_string(),
                        ShapeDim::Symbolic(s) => s.clone(),
                    })
                    .collect();
                write!(f, "tensor [{}]", parts.join(", "))
            }
            ValueType::List => write!(f, "list"),
            ValueType::Dict => write!(f, "dict"),
            ValueType::Void => write!(f, "nothing"),
        }
    }
}

/// Summary returned when the Setu Brain finishes verifying a program.
#[derive(Debug, Clone)]
pub struct CheckReport {
    pub allowed_capabilities: Vec<String>,
    pub rules_checked: usize,
    pub functions_checked: usize,
    pub tests_checked: usize,
    pub function_return_types: HashMap<String, ValueType>,
}

/// Plain-English error caught before code ever runs.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckError {
    pub kind: String,
    pub message: String,
    pub line: usize,
    pub hint: String,
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} on line {}:\n  {}\n  Fix: {}",
            self.kind, self.line, self.message, self.hint
        )
    }
}

struct FunctionSig {
    def: FunctionDef,
    return_type: ValueType,
}

#[derive(Default)]
struct FuncContext {
    is_fast: bool,
    is_pure: bool,
    forbidden_caps: HashSet<String>,
    inferred_returns: Vec<ValueType>,
}

/// Runs Step 4 (The Setu Brain) across the entire AST.
pub fn check(program: &Program) -> Result<CheckReport, CheckError> {
    let mut checker = Checker::new();
    checker.check_program(program)
}

struct Checker {
    allowed_caps: HashSet<String>,
    allowed_list: Vec<String>,
    rules: HashMap<String, RuleDef>,
    functions: HashMap<String, FunctionSig>,
    globals: HashMap<String, ValueType>,
}

impl Checker {
    fn new() -> Self {
        Self {
            allowed_caps: HashSet::new(),
            allowed_list: Vec::new(),
            rules: HashMap::new(),
            functions: HashMap::new(),
            globals: HashMap::new(),
        }
    }

    fn check_program(&mut self, program: &Program) -> Result<CheckReport, CheckError> {
        // Pass 1: Collect capabilities, rules, and function signatures
        for item in &program.items {
            match item {
                Item::Allow { capabilities, .. } => {
                    for cap in capabilities {
                        if self.allowed_caps.insert(cap.clone()) {
                            self.allowed_list.push(cap.clone());
                        }
                    }
                }
                Item::Rule(rule) => {
                    if self.rules.contains_key(&rule.name) {
                        return Err(CheckError {
                            kind: "Rule Error".into(),
                            message: format!("Rule '{}' is defined more than once.", rule.name),
                            line: rule.line,
                            hint: "Give each safety rule a unique name.".into(),
                        });
                    }
                    self.rules.insert(rule.name.clone(), rule.clone());
                }
                Item::Function(func) => {
                    if self.functions.contains_key(&func.name) {
                        return Err(CheckError {
                            kind: "Function Error".into(),
                            message: format!("Function '{}' is defined more than once.", func.name),
                            line: func.line,
                            hint: "Rename one of the functions so every function has a unique name.".into(),
                        });
                    }
                    self.functions.insert(
                        func.name.clone(),
                        FunctionSig {
                            def: func.clone(),
                            return_type: ValueType::Void,
                        },
                    );
                }
                Item::Stmt(_) | Item::Use { .. } | Item::Test(_) => {}
            }
        }

        // Pass 2: Validate every function body & attached safety rules
        let func_names: Vec<String> = self.functions.keys().cloned().collect();
        for name in &func_names {
            let func = self.functions[name].def.clone();
            let ret_type = self.check_function(&func)?;
            if let Some(sig) = self.functions.get_mut(name) {
                sig.return_type = ret_type;
            }
        }

        // Pass 3: Validate top-level statements and test blocks
        let mut top_vars = self.globals.clone();
        let mut top_ctx = FuncContext::default();
        let mut tests_checked = 0usize;
        for item in &program.items {
            match item {
                Item::Stmt(stmt) => self.check_stmt(stmt, &mut top_vars, &mut top_ctx)?,
                Item::Test(test_def) => {
                    let mut test_vars = HashMap::new();
                    let mut test_ctx = FuncContext::default();
                    for stmt in &test_def.body {
                        self.check_stmt(stmt, &mut test_vars, &mut test_ctx)?;
                    }
                    tests_checked += 1;
                }
                _ => {}
            }
        }

        let function_return_types = self
            .functions
            .iter()
            .map(|(k, v)| (k.clone(), v.return_type.clone()))
            .collect();

        Ok(CheckReport {
            allowed_capabilities: self.allowed_list.clone(),
            rules_checked: self.rules.len(),
            functions_checked: self.functions.len(),
            tests_checked,
            function_return_types,
        })
    }

    fn check_function(&self, func: &FunctionDef) -> Result<ValueType, CheckError> {
        let mut vars: HashMap<String, ValueType> = HashMap::new();
        let empty_ctx = FuncContext::default();
        for param in &func.params {
            let pty = param_type_to_value(&param.param_type);
            if let Some(def_expr) = &param.default {
                let dty = self.check_expr(def_expr, &vars, &empty_ctx, func.line)?;
                if pty != ValueType::Unknown && dty != ValueType::Unknown && pty != dty {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!(
                            "Default value for '{}' in '{}' has type {dty}, expected {pty}.",
                            param.name, func.name
                        ),
                        line: func.line,
                        hint: format!("Give '{}' a default value of type {pty}.", param.name),
                    });
                }
            }
            vars.insert(param.name.clone(), pty);
        }

        let mut ctx = FuncContext {
            is_fast: func.is_fast,
            is_pure: func.is_pure,
            forbidden_caps: HashSet::new(),
            inferred_returns: Vec::new(),
        };

        // Verify all attached rules exist, are type-safe, and gather forbidden capabilities
        for rule_name in &func.under_rules {
            let rule = self.rules.get(rule_name).ok_or_else(|| CheckError {
                kind: "Rule Error".into(),
                message: format!(
                    "Function '{}' says 'under {rule_name}', but no rule named '{rule_name}' exists.",
                    func.name
                ),
                line: func.line,
                hint: format!("Define 'rule {rule_name}:' above or remove 'under {rule_name}'."),
            })?;

            for clause in &rule.clauses {
                match clause {
                    RuleClause::Must { expr, line } => {
                        let ty = self.check_expr(expr, &vars, &ctx, *line)?;
                        if ty != ValueType::Bool && ty != ValueType::Unknown {
                            return Err(CheckError {
                                kind: "Rule Error".into(),
                                message: format!(
                                    "'must' condition in rule '{rule_name}' must be true/false (bool), got {ty}."
                                ),
                                line: *line,
                                hint: "Write a comparison like 'must speed <= 2 mps'.".into(),
                            });
                        }
                    }
                    RuleClause::No { capability, line } => {
                        // Also check if the function placement itself violates `no <target>`
                        if let Some(target) = &func.target {
                            let target_name = match target {
                                Target::Robot => "robot",
                                Target::Gpu => "gpu",
                                Target::Cloud => "cloud",
                                Target::Edge => "edge",
                                Target::Custom(s) => s.as_str(),
                            };
                            if capability == target_name
                                || (capability == "net" && target_name == "cloud")
                            {
                                return Err(CheckError {
                                    kind: "Safety Rule Violation".into(),
                                    message: format!(
                                        "Function '{}' runs 'on {target_name}', which breaks rule '{rule_name}' ('no {capability}').",
                                        func.name
                                    ),
                                    line: *line,
                                    hint: format!("Remove 'no {capability}' or move this function off '{target_name}'."),
                                });
                            }
                        }
                        ctx.forbidden_caps.insert(capability.clone());
                    }
                }
            }
        }

        for stmt in &func.body {
            self.check_stmt(stmt, &mut vars, &mut ctx)?;
        }

        if ctx.inferred_returns.is_empty() {
            Ok(ValueType::Void)
        } else {
            Ok(ctx.inferred_returns[0].clone())
        }
    }

    fn check_stmt(
        &self,
        stmt: &Stmt,
        vars: &mut HashMap<String, ValueType>,
        ctx: &mut FuncContext,
    ) -> Result<(), CheckError> {
        match stmt {
            Stmt::Assign { name, value, line } => {
                let ty = self.check_expr(value, vars, ctx, *line)?;
                vars.insert(name.clone(), ty);
                Ok(())
            }
            Stmt::IndexAssign {
                object,
                index,
                value,
                line,
            } => {
                let obj_ty = vars.get(object).cloned().ok_or_else(|| CheckError {
                    kind: "Name Error".into(),
                    message: format!("Variable '{object}' was used before it was created."),
                    line: *line,
                    hint: format!("Create '{object}' first, e.g. {object} = {{}} or {object} = []"),
                })?;
                let idx_ty = self.check_expr(index, vars, ctx, *line)?;
                self.check_expr(value, vars, ctx, *line)?;
                if obj_ty == ValueType::Dict && idx_ty != ValueType::Text && idx_ty != ValueType::Unknown {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("Dictionary key must be text, got {idx_ty}."),
                        line: *line,
                        hint: "Use a text key like scores[\"alice\"] = 95.".into(),
                    });
                }
                if obj_ty == ValueType::List && idx_ty != ValueType::Num && idx_ty != ValueType::Unknown {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("List index must be a number, got {idx_ty}."),
                        line: *line,
                        hint: "Use a numeric index like items[0] = 10.".into(),
                    });
                }
                Ok(())
            }
            Stmt::Say { expr, line } => {
                self.require_capability("console", "say", *line, ctx)?;
                self.check_expr(expr, vars, ctx, *line)?;
                Ok(())
            }
            Stmt::Stop { expr, line } => {
                let ty = self.check_expr(expr, vars, ctx, *line)?;
                if ty != ValueType::Text && ty != ValueType::Unknown {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("'stop' expects a text error message, got {ty}."),
                        line: *line,
                        hint: "Write a message in quotes, like: stop \"Unsafe speed!\"".into(),
                    });
                }
                Ok(())
            }
            Stmt::Give { expr, line } => {
                let ty = match expr {
                    Some(e) => self.check_expr(e, vars, ctx, *line)?,
                    None => ValueType::Void,
                };
                ctx.inferred_returns.push(ty);
                Ok(())
            }
            Stmt::If {
                branches,
                else_body,
                line,
            } => {
                for (cond, body) in branches {
                    let cond_ty = self.check_expr(cond, vars, ctx, *line)?;
                    if cond_ty != ValueType::Bool && cond_ty != ValueType::Unknown {
                        return Err(CheckError {
                            kind: "Type Error".into(),
                            message: format!("'if' condition must be true/false (bool), got {cond_ty}."),
                            line: *line,
                            hint: "Use a comparison like 'speed > 2 mps' or 'age >= 18'.".into(),
                        });
                    }
                    let mut branch_vars = vars.clone();
                    for s in body {
                        self.check_stmt(s, &mut branch_vars, ctx)?;
                    }
                }
                if let Some(body) = else_body {
                    let mut else_vars = vars.clone();
                    for s in body {
                        self.check_stmt(s, &mut else_vars, ctx)?;
                    }
                }
                Ok(())
            }
            Stmt::While { cond, body, line } => {
                if ctx.is_fast {
                    return Err(CheckError {
                        kind: "Real-Time Safety Error".into(),
                        message: "Cannot use a 'while' loop inside a 'fast' (real-time) function.".into(),
                        line: *line,
                        hint: "Use 'repeat N times:' instead so the robot/system timing stays predictable.".into(),
                    });
                }
                let cond_ty = self.check_expr(cond, vars, ctx, *line)?;
                if cond_ty != ValueType::Bool && cond_ty != ValueType::Unknown {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("'while' condition must be true/false (bool), got {cond_ty}."),
                        line: *line,
                        hint: "Write a true/false condition after 'while'.".into(),
                    });
                }
                let mut loop_vars = vars.clone();
                for s in body {
                    self.check_stmt(s, &mut loop_vars, ctx)?;
                }
                Ok(())
            }
            Stmt::For {
                var,
                iter,
                body,
                line,
            } => {
                self.check_expr(iter, vars, ctx, *line)?;
                let mut loop_vars = vars.clone();
                loop_vars.insert(var.clone(), ValueType::Unknown);
                for s in body {
                    self.check_stmt(s, &mut loop_vars, ctx)?;
                }
                Ok(())
            }
            Stmt::Repeat { count, body, line } => {
                let count_ty = self.check_expr(count, vars, ctx, *line)?;
                if count_ty != ValueType::Num && count_ty != ValueType::Unknown {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("'repeat' count must be a plain number, got {count_ty}."),
                        line: *line,
                        hint: "Write a whole number like: repeat 5 times:".into(),
                    });
                }
                let mut loop_vars = vars.clone();
                for s in body {
                    self.check_stmt(s, &mut loop_vars, ctx)?;
                }
                Ok(())
            }
            Stmt::Goal {
                clauses, line, ..
            } => {
                if ctx.is_fast {
                    return Err(CheckError {
                        kind: "Real-Time Safety Error".into(),
                        message: "Cannot place an AI 'goal' block directly inside a 'fast' function.".into(),
                        line: *line,
                        hint: "Keep 'goal' blocks outside 'fast' loops so real-time execution stays deterministic.".into(),
                    });
                }
                for clause in clauses {
                    if let RuleClause::Must { expr, line: cline } = clause {
                        // Allow `output` placeholder in goal `must` checks
                        let mut goal_vars = vars.clone();
                        goal_vars.entry("output".into()).or_insert(ValueType::Unknown);
                        self.check_expr(expr, &goal_vars, ctx, *cline)?;
                    }
                }
                Ok(())
            }
            Stmt::Must { expr, line } => {
                let ty = self.check_expr(expr, vars, ctx, *line)?;
                if ty != ValueType::Bool && ty != ValueType::Unknown {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("'must' condition must be true/false (bool), got {ty}."),
                        line: *line,
                        hint: "Write a comparison like: must total == 10".into(),
                    });
                }
                Ok(())
            }
            Stmt::Expr { expr, line } => {
                self.check_expr(expr, vars, ctx, *line)?;
                Ok(())
            }
        }
    }

    fn require_capability(
        &self,
        cap: &str,
        action: &str,
        line: usize,
        ctx: &FuncContext,
    ) -> Result<(), CheckError> {
        if ctx.is_pure {
            return Err(CheckError {
                kind: "Purity Error".into(),
                message: format!("Cannot use '{action}' (needs '{cap}') inside a 'pure' function."),
                line,
                hint: "Remove 'pure' from this function or return a value instead of doing side effects.".into(),
            });
        }
        if ctx.forbidden_caps.contains(cap) {
            return Err(CheckError {
                kind: "Safety Rule Violation".into(),
                message: format!("Cannot use '{action}' because an attached rule forbids '{cap}' ('no {cap}')."),
                line,
                hint: format!("Remove the '{action}' action or update the safety rule."),
            });
        }
        if !self.allowed_caps.contains(cap) {
            return Err(CheckError {
                kind: "Permission Error".into(),
                message: format!("Used '{action}', which needs '{cap}' permission."),
                line,
                hint: format!("Add 'allow {cap}' at the top of your .setu file."),
            });
        }
        Ok(())
    }

    fn check_expr(
        &self,
        expr: &Expr,
        vars: &HashMap<String, ValueType>,
        ctx: &FuncContext,
        line: usize,
    ) -> Result<ValueType, CheckError> {
        match expr {
            Expr::Int(_) | Expr::Float(_) => Ok(ValueType::Num),
            Expr::UnitNumber { unit, .. } => Ok(ValueType::Unit(unit.clone())),
            Expr::Text(s) => {
                for part in split_interpolated_text(s) {
                    if let TextPart::Var(ident) = part
                        && !vars.contains_key(&ident)
                    {
                        return Err(CheckError {
                            kind: "Name Error".into(),
                            message: format!(
                                "String interpolation '{{{ident}}}' refers to unknown variable '{ident}'."
                            ),
                            line,
                            hint: format!("Define '{ident} = ...' before using '{{{ident}}}' inside quotes."),
                        });
                    }
                }
                Ok(ValueType::Text)
            }
            Expr::Bool(_) => Ok(ValueType::Bool),
            Expr::List(items) => {
                for item in items {
                    self.check_expr(item, vars, ctx, line)?;
                }
                Ok(ValueType::List)
            }
            Expr::ListComp {
                expr,
                var,
                iter,
                cond,
            } => {
                let iter_ty = self.check_expr(iter, vars, ctx, line)?;
                if iter_ty != ValueType::List && iter_ty != ValueType::Unknown {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("List comprehension expects a list or range(...), got {iter_ty}."),
                        line,
                        hint: "Write e.g. [x * 2 for x in range(5)].".into(),
                    });
                }
                let mut comp_vars = vars.clone();
                comp_vars.insert(var.clone(), ValueType::Num);
                if let Some(c) = cond {
                    let cty = self.check_expr(c, &comp_vars, ctx, line)?;
                    if cty != ValueType::Bool && cty != ValueType::Unknown {
                        return Err(CheckError {
                            kind: "Type Error".into(),
                            message: format!("Filter 'if' in list comprehension must be bool, got {cty}."),
                            line,
                            hint: "Write e.g. [x for x in nums if x > 0].".into(),
                        });
                    }
                }
                self.check_expr(expr, &comp_vars, ctx, line)?;
                Ok(ValueType::List)
            }
            Expr::Dict(entries) => {
                for (k, v) in entries {
                    let kt = self.check_expr(k, vars, ctx, line)?;
                    if kt != ValueType::Text && kt != ValueType::Unknown {
                        return Err(CheckError {
                            kind: "Type Error".into(),
                            message: format!("Dictionary keys must be text, got {kt}."),
                            line,
                            hint: "Use quoted keys like {\"score\": 95}.".into(),
                        });
                    }
                    self.check_expr(v, vars, ctx, line)?;
                }
                Ok(ValueType::Dict)
            }
            Expr::Ident(name) => vars.get(name).cloned().ok_or_else(|| CheckError {
                kind: "Name Error".into(),
                message: format!("Variable '{name}' was used before it was created."),
                line,
                hint: format!("Set it first before using it, like: {name} = ..."),
            }),
            Expr::Unary { op, expr } => {
                let ty = self.check_expr(expr, vars, ctx, line)?;
                match op {
                    UnaryOp::Neg => match ty {
                        ValueType::Num | ValueType::Unit(_) | ValueType::Tensor(_) | ValueType::Unknown => Ok(ty),
                        other => Err(CheckError {
                            kind: "Type Error".into(),
                            message: format!("Cannot put '-' in front of {other}."),
                            line,
                            hint: "Negation '-' only works on numbers, units, or tensors.".into(),
                        }),
                    },
                    UnaryOp::Not => match ty {
                        ValueType::Bool | ValueType::Unknown => Ok(ValueType::Bool),
                        other => Err(CheckError {
                            kind: "Type Error".into(),
                            message: format!("'not' expects a true/false value, got {other}."),
                            line,
                            hint: "Use 'not' only with true/false conditions.".into(),
                        }),
                    },
                }
            }
            Expr::Binary { left, op, right } => {
                let lt = self.check_expr(left, vars, ctx, line)?;
                let rt = self.check_expr(right, vars, ctx, line)?;
                self.check_binary(&lt, *op, &rt, line)
            }
            Expr::Call { callee, args } => self.check_call(callee, args, vars, ctx, line),
            Expr::Field { object, name } => {
                let obj_ty = self.check_expr(object, vars, ctx, line)?;
                if name == "length" {
                    let _ = obj_ty;
                    Ok(ValueType::Num)
                } else {
                    Ok(ValueType::Unknown)
                }
            }
            Expr::Index { object, index } => {
                let obj_ty = self.check_expr(object, vars, ctx, line)?;
                let idx_ty = self.check_expr(index, vars, ctx, line)?;
                if obj_ty == ValueType::Dict {
                    if idx_ty != ValueType::Text && idx_ty != ValueType::Unknown {
                        return Err(CheckError {
                            kind: "Type Error".into(),
                            message: format!("Dictionary lookup key must be text, got {idx_ty}."),
                            line,
                            hint: "Use a text key like scores[\"alice\"].".into(),
                        });
                    }
                    return Ok(ValueType::Num);
                }
                if idx_ty != ValueType::Num && idx_ty != ValueType::Unknown {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("List/tensor index must be a number, got {idx_ty}."),
                        line,
                        hint: "Use a number inside [...], like items[0].".into(),
                    });
                }
                Ok(ValueType::Num)
            }
        }
    }

    fn check_binary(
        &self,
        lt: &ValueType,
        op: BinaryOp,
        rt: &ValueType,
        line: usize,
    ) -> Result<ValueType, CheckError> {
        if *lt == ValueType::Unknown || *rt == ValueType::Unknown {
            return match op {
                BinaryOp::Eq | BinaryOp::NotEq | BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq | BinaryOp::And | BinaryOp::Or => Ok(ValueType::Bool),
                _ => Ok(ValueType::Unknown),
            };
        }

        match op {
            BinaryOp::DotMul => self.check_tensor_dot(lt, rt, line),

            BinaryOp::Add | BinaryOp::Sub => match (lt, rt) {
                (ValueType::Num, ValueType::Num) => Ok(ValueType::Num),
                (ValueType::Text, ValueType::Text) if op == BinaryOp::Add => Ok(ValueType::Text),
                (ValueType::Unit(u1), ValueType::Unit(u2)) if u1 == u2 => {
                    Ok(ValueType::Unit(u1.clone()))
                }
                (ValueType::Unit(u1), ValueType::Unit(u2)) => Err(CheckError {
                    kind: "Unit Error".into(),
                    message: format!("Cannot combine '{u1}' and '{u2}' directly."),
                    line,
                    hint: format!("Convert both values to the same unit (e.g. both '{u1}' or both '{u2}')."),
                }),
                (ValueType::Unit(u), ValueType::Num) | (ValueType::Num, ValueType::Unit(u)) => {
                    Err(CheckError {
                        kind: "Unit Error".into(),
                        message: format!("Cannot add/subtract '{u}' and a plain number without a unit."),
                        line,
                        hint: format!("Add '{u}' to the plain number so both sides match."),
                    })
                }
                (ValueType::Tensor(d1), ValueType::Tensor(d2)) => {
                    if d1 != d2 {
                        return Err(CheckError {
                            kind: "Tensor Shape Error".into(),
                            message: format!("Cannot add/subtract {lt} and {rt}: shapes don't match."),
                            line,
                            hint: "Both tensors must have identical shapes for '+' or '-'.".into(),
                        });
                    }
                    Ok(ValueType::Tensor(d1.clone()))
                }
                _ => Err(CheckError {
                    kind: "Type Error".into(),
                    message: format!("Cannot use '+'/'-' between {lt} and {rt}."),
                    line,
                    hint: "Make sure both sides have compatible types.".into(),
                }),
            },

            BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => match (lt, rt) {
                (ValueType::Num, ValueType::Num) => Ok(ValueType::Num),
                (ValueType::Unit(u), ValueType::Num) | (ValueType::Num, ValueType::Unit(u))
                    if op != BinaryOp::Mod =>
                {
                    Ok(ValueType::Unit(u.clone()))
                }
                (ValueType::Unit(u1), ValueType::Unit(u2)) if op == BinaryOp::Div => {
                    if u1 == u2 {
                        Ok(ValueType::Num)
                    } else if u1 == "meters" && u2 == "seconds" {
                        Ok(ValueType::Unit("mps".into()))
                    } else {
                        Ok(ValueType::Unit(format!("{u1}_per_{u2}")))
                    }
                }
                (ValueType::Unit(u1), ValueType::Unit(u2)) if op == BinaryOp::Mul => {
                    if (u1 == "mps" && u2 == "seconds") || (u1 == "seconds" && u2 == "mps") {
                        Ok(ValueType::Unit("meters".into()))
                    } else {
                        Ok(ValueType::Unit(format!("{u1}_{u2}")))
                    }
                }
                (ValueType::Tensor(d), ValueType::Num)
                | (ValueType::Num, ValueType::Tensor(d))
                    if op == BinaryOp::Mul || op == BinaryOp::Div =>
                {
                    Ok(ValueType::Tensor(d.clone()))
                }
                (ValueType::Tensor(d1), ValueType::Tensor(d2)) if op == BinaryOp::Mul => {
                    if d1 != d2 {
                        return Err(CheckError {
                            kind: "Tensor Shape Error".into(),
                            message: format!("Cannot multiply {lt} and {rt}: shapes don't match."),
                            line,
                            hint: "Both tensors must have identical shapes for elementwise '*', or use 'dot' for matrix multiplication.".into(),
                        });
                    }
                    Ok(ValueType::Tensor(d1.clone()))
                }
                _ => Err(CheckError {
                    kind: "Type Error".into(),
                    message: format!("Cannot multiply/divide {lt} and {rt}."),
                    line,
                    hint: "Check that both sides are numbers, compatible units, or tensors.".into(),
                }),
            },

            BinaryOp::Eq | BinaryOp::NotEq | BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq => {
                match (lt, rt) {
                    (ValueType::Unit(u1), ValueType::Unit(u2)) if u1 != u2 => Err(CheckError {
                        kind: "Unit Error".into(),
                        message: format!("Cannot compare '{u1}' with '{u2}'."),
                        line,
                        hint: format!("Compare '{u1}' with '{u1}' so the physics units match."),
                    }),
                    (ValueType::Unit(u), ValueType::Num) | (ValueType::Num, ValueType::Unit(u)) => {
                        Err(CheckError {
                            kind: "Unit Error".into(),
                            message: format!("Cannot compare '{u}' with a plain number."),
                            line,
                            hint: format!("Write the unit on the number too, like '2 {u}'."),
                        })
                    }
                    _ if std::mem::discriminant(lt) == std::mem::discriminant(rt) => Ok(ValueType::Bool),
                    _ => Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("Cannot compare {lt} with {rt}."),
                        line,
                        hint: "Compare values of the same type.".into(),
                    }),
                }
            }

            BinaryOp::And | BinaryOp::Or => {
                if *lt == ValueType::Bool && *rt == ValueType::Bool {
                    Ok(ValueType::Bool)
                } else {
                    Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("'and'/'or' require true/false values, got {lt} and {rt}."),
                        line,
                        hint: "Combine two comparisons, like 'speed > 0 mps and speed <= 2 mps'.".into(),
                    })
                }
            }
        }
    }

    fn check_tensor_dot(
        &self,
        lt: &ValueType,
        rt: &ValueType,
        line: usize,
    ) -> Result<ValueType, CheckError> {
        let (ValueType::Tensor(ld), ValueType::Tensor(rd)) = (lt, rt) else {
            return Err(CheckError {
                kind: "Tensor Shape Error".into(),
                message: format!("'dot' only works on tensors, got {lt} dot {rt}."),
                line,
                hint: "Use 'dot' between two tensors like 'input [32, 128] dot weights [128, 64]'.".into(),
            });
        };

        if ld.len() != 2 || rd.len() != 2 {
            return Err(CheckError {
                kind: "Tensor Shape Error".into(),
                message: format!(
                    "'dot' currently expects 2D matrices, got {lt} dot {rt}."
                ),
                line,
                hint: "Give both tensors 2 dimensions like [rows, cols].".into(),
            });
        }

        if ld[1] != rd[0] {
            return Err(CheckError {
                kind: "Tensor Shape Error".into(),
                message: format!(
                    "Tensor shape mismatch in 'dot': {lt} cannot multiply with {rt} (inner dimensions {:?} and {:?} don't match).",
                    ld[1], rd[0]
                ),
                line,
                hint: "Make sure the second number of the left tensor matches the first number of the right tensor.".into(),
            });
        }

        Ok(ValueType::Tensor(vec![ld[0].clone(), rd[1].clone()]))
    }

    fn check_call(
        &self,
        callee: &Expr,
        args: &[Expr],
        vars: &HashMap<String, ValueType>,
        ctx: &FuncContext,
        line: usize,
    ) -> Result<ValueType, CheckError> {
        // Handle Python-style method calls like list.append(x), text.upper(), dict.has(k)
        if let Expr::Field { object, name } = callee {
            let obj_ty = self.check_expr(object, vars, ctx, line)?;
            for arg in args {
                self.check_expr(arg, vars, ctx, line)?;
            }
            return match (obj_ty, name.as_str()) {
                (ValueType::List, "append") if args.len() == 1 => Ok(ValueType::Void),
                (ValueType::List, "sum") if args.is_empty() => Ok(ValueType::Num),
                (ValueType::Text, "upper") | (ValueType::Text, "lower") if args.is_empty() => {
                    Ok(ValueType::Text)
                }
                (ValueType::Text, "contains") if args.len() == 1 => Ok(ValueType::Bool),
                (ValueType::Dict, "has") if args.len() == 1 => Ok(ValueType::Bool),
                (ty, method) => Err(CheckError {
                    kind: "Method Error".into(),
                    message: format!("Unknown method '.{method}()' (or wrong arguments) for {ty}."),
                    line,
                    hint: "Available methods: list.append(x), list.sum(), text.upper(), text.lower(), text.contains(s), dict.has(k).".into(),
                }),
            };
        }

        let Expr::Ident(fn_name) = callee else {
            for arg in args {
                self.check_expr(arg, vars, ctx, line)?;
            }
            return Ok(ValueType::Unknown);
        };

        // Built-in Pythonic & AI/Robotics functions
        match fn_name.as_str() {
            "range" => {
                if args.is_empty() || args.len() > 2 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'range' expects 1 or 2 number arguments, got {}.", args.len()),
                        line,
                        hint: "Write e.g. range(5) or range(1, 10).".into(),
                    });
                }
                for arg in args {
                    let ty = self.check_expr(arg, vars, ctx, line)?;
                    if ty != ValueType::Num && ty != ValueType::Unknown {
                        return Err(CheckError {
                            kind: "Type Error".into(),
                            message: format!("'range' arguments must be numbers, got {ty}."),
                            line,
                            hint: "Pass whole numbers like range(1, 6).".into(),
                        });
                    }
                }
                return Ok(ValueType::List);
            }
            "len" => {
                if args.len() != 1 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'len' expects 1 argument, got {}.", args.len()),
                        line,
                        hint: "Write e.g. len(items) or len(text).".into(),
                    });
                }
                let ty = self.check_expr(&args[0], vars, ctx, line)?;
                match ty {
                    ValueType::List | ValueType::Text | ValueType::Tensor(_) | ValueType::Dict | ValueType::Unknown => {
                        return Ok(ValueType::Num);
                    }
                    other => {
                        return Err(CheckError {
                            kind: "Type Error".into(),
                            message: format!("Cannot take len() of {other}."),
                            line,
                            hint: "Use len() on a list, text, dict, or tensor.".into(),
                        });
                    }
                }
            }
            "sum" => {
                if args.len() != 1 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'sum' expects 1 list argument, got {}.", args.len()),
                        line,
                        hint: "Write e.g. sum(scores).".into(),
                    });
                }
                let ty = self.check_expr(&args[0], vars, ctx, line)?;
                if ty != ValueType::List && ty != ValueType::Unknown {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("'sum' expects a list, got {ty}."),
                        line,
                        hint: "Pass a list of numbers like sum([1, 2, 3]).".into(),
                    });
                }
                return Ok(ValueType::Num);
            }
            "abs" | "round" => {
                if args.len() != 1 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'{fn_name}' expects 1 number argument, got {}.", args.len()),
                        line,
                        hint: format!("Write e.g. {fn_name}(-5)."),
                    });
                }
                let ty = self.check_expr(&args[0], vars, ctx, line)?;
                return match ty {
                    ValueType::Unit(u) => Ok(ValueType::Unit(u)),
                    ValueType::Num | ValueType::Unknown => Ok(ValueType::Num),
                    other => Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("'{fn_name}' expects a number, got {other}."),
                        line,
                        hint: format!("Pass a number into {fn_name}()."),
                    }),
                };
            }
            "min" | "max" => {
                if args.len() != 2 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'{fn_name}' expects 2 arguments, got {}.", args.len()),
                        line,
                        hint: format!("Write e.g. {fn_name}(a, b)."),
                    });
                }
                let t1 = self.check_expr(&args[0], vars, ctx, line)?;
                let t2 = self.check_expr(&args[1], vars, ctx, line)?;
                if t1 != t2 && t1 != ValueType::Unknown && t2 != ValueType::Unknown {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("'{fn_name}' inputs must match, got {t1} and {t2}."),
                        line,
                        hint: "Pass two values of the same number or unit type.".into(),
                    });
                }
                return Ok(t1);
            }
            "zeros" | "ones" | "fill" => {
                let expected_args = if fn_name == "fill" { 3 } else { 2 };
                if args.len() != expected_args {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!(
                            "'{fn_name}' expects {expected_args} argument(s), got {}.",
                            args.len()
                        ),
                        line,
                        hint: format!("Write e.g. {fn_name}(32, 128) to create a tensor."),
                    });
                }
                let mut dims = Vec::new();
                for arg in &args[..2] {
                    let ty = self.check_expr(arg, vars, ctx, line)?;
                    if ty != ValueType::Num && ty != ValueType::Unknown {
                        return Err(CheckError {
                            kind: "Type Error".into(),
                            message: format!("Tensor size in '{fn_name}' must be a number, got {ty}."),
                            line,
                            hint: "Pass whole numbers for rows and columns, like ones(32, 128).".into(),
                        });
                    }
                    if let Expr::Int(n) = arg {
                        dims.push(ShapeDim::Fixed(*n));
                    } else {
                        dims.push(ShapeDim::Symbolic("?".into()));
                    }
                }
                if fn_name == "fill" {
                    let val_ty = self.check_expr(&args[2], vars, ctx, line)?;
                    if val_ty != ValueType::Num && val_ty != ValueType::Unknown {
                        return Err(CheckError {
                            kind: "Type Error".into(),
                            message: format!("Fill value in 'fill' must be a number, got {val_ty}."),
                            line,
                            hint: "Pass a number as the 3rd argument, like fill(4, 4, 1.0).".into(),
                        });
                    }
                }
                return Ok(ValueType::Tensor(dims));
            }
            "tensor_mean" => {
                if args.len() != 1 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'tensor_mean' expects 1 tensor argument, got {}.", args.len()),
                        line,
                        hint: "Pass one tensor, like: tensor_mean(output)".into(),
                    });
                }
                let ty = self.check_expr(&args[0], vars, ctx, line)?;
                if !matches!(ty, ValueType::Tensor(_) | ValueType::Unknown) {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("'tensor_mean' expects a tensor, got {ty}."),
                        line,
                        hint: "Pass a tensor produced by ones(), zeros(), fill(), or 'dot'.".into(),
                    });
                }
                return Ok(ValueType::Num);
            }
            "transpose" => {
                if args.len() != 1 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'transpose' expects 1 tensor argument, got {}.", args.len()),
                        line,
                        hint: "Write e.g. transpose(X)".into(),
                    });
                }
                let ty = self.check_expr(&args[0], vars, ctx, line)?;
                match ty {
                    ValueType::Tensor(dims) if dims.len() == 2 => {
                        return Ok(ValueType::Tensor(vec![dims[1].clone(), dims[0].clone()]));
                    }
                    ValueType::Unknown => return Ok(ValueType::Unknown),
                    other => {
                        return Err(CheckError {
                            kind: "Tensor Shape Error".into(),
                            message: format!("'transpose' expects a 2D tensor, got {other}."),
                            line,
                            hint: "Pass a 2D tensor like [rows, cols].".into(),
                        });
                    }
                }
            }
            "tensor_get" => {
                if args.len() != 3 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'tensor_get' expects 3 arguments (tensor, row, col), got {}.", args.len()),
                        line,
                        hint: "Write e.g. tensor_get(weights, 0, 0)".into(),
                    });
                }
                let tty = self.check_expr(&args[0], vars, ctx, line)?;
                if !matches!(tty, ValueType::Tensor(_) | ValueType::Unknown) {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("First argument to 'tensor_get' must be a tensor, got {tty}."),
                        line,
                        hint: "Pass a tensor variable as the first argument.".into(),
                    });
                }
                self.check_expr(&args[1], vars, ctx, line)?;
                self.check_expr(&args[2], vars, ctx, line)?;
                return Ok(ValueType::Num);
            }
            "tensor_set" => {
                if args.len() != 4 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'tensor_set' expects 4 arguments (tensor, row, col, value), got {}.", args.len()),
                        line,
                        hint: "Write e.g. tensor_set(data, 0, 1, 5.0)".into(),
                    });
                }
                let tty = self.check_expr(&args[0], vars, ctx, line)?;
                if !matches!(tty, ValueType::Tensor(_) | ValueType::Unknown) {
                    return Err(CheckError {
                        kind: "Type Error".into(),
                        message: format!("First argument to 'tensor_set' must be a tensor, got {tty}."),
                        line,
                        hint: "Pass a tensor variable as the first argument.".into(),
                    });
                }
                self.check_expr(&args[1], vars, ctx, line)?;
                self.check_expr(&args[2], vars, ctx, line)?;
                self.check_expr(&args[3], vars, ctx, line)?;
                return Ok(ValueType::Void);
            }
            "to_text" => {
                if args.len() != 1 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'to_text' expects 1 argument, got {}.", args.len()),
                        line,
                        hint: "Write e.g. to_text(score)".into(),
                    });
                }
                self.check_expr(&args[0], vars, ctx, line)?;
                return Ok(ValueType::Text);
            }
            "fetch" | "http_get" | "send_net" => {
                self.require_capability("net", fn_name, line, ctx)?;
                for arg in args {
                    self.check_expr(arg, vars, ctx, line)?;
                }
                return Ok(ValueType::Text);
            }
            "send_motor" | "move_motor" => {
                self.require_capability("motors", fn_name, line, ctx)?;
                for arg in args {
                    self.check_expr(arg, vars, ctx, line)?;
                }
                return Ok(ValueType::Void);
            }
            "read_file" => {
                self.require_capability("files", fn_name, line, ctx)?;
                if args.len() != 1 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'read_file' expects 1 path argument, got {}.", args.len()),
                        line,
                        hint: "Write e.g. read_file(\"data.txt\")".into(),
                    });
                }
                self.check_expr(&args[0], vars, ctx, line)?;
                return Ok(ValueType::Text);
            }
            "write_file" => {
                self.require_capability("files", fn_name, line, ctx)?;
                if args.len() != 2 {
                    return Err(CheckError {
                        kind: "Argument Error".into(),
                        message: format!("'write_file' expects 2 arguments (path, content), got {}.", args.len()),
                        line,
                        hint: "Write e.g. write_file(\"report.html\", html)".into(),
                    });
                }
                self.check_expr(&args[0], vars, ctx, line)?;
                self.check_expr(&args[1], vars, ctx, line)?;
                return Ok(ValueType::Bool);
            }
            _ => {}
        }

        let sig = self.functions.get(fn_name).ok_or_else(|| CheckError {
            kind: "Name Error".into(),
            message: format!("Unknown function '{fn_name}'."),
            line,
            hint: format!("Define 'to {fn_name}(...):' first or check the spelling."),
        })?;

        let required_count = sig
            .def
            .params
            .iter()
            .filter(|p| p.default.is_none())
            .count();

        if args.len() < required_count || args.len() > sig.def.params.len() {
            return Err(CheckError {
                kind: "Argument Error".into(),
                message: format!(
                    "Function '{}' expects {} to {} argument(s), but got {}.",
                    fn_name,
                    required_count,
                    sig.def.params.len(),
                    args.len()
                ),
                line,
                hint: "Pass all required inputs listed in the function definition.".into(),
            });
        }

        // Check argument types, units, shapes, AND static `must` rule violations!
        let mut const_env: HashMap<String, Expr> = HashMap::new();
        for (idx, param) in sig.def.params.iter().enumerate() {
            let arg_expr = if let Some(provided) = args.get(idx) {
                let arg_ty = self.check_expr(provided, vars, ctx, line)?;
                let expected = param_type_to_value(&param.param_type);
                if expected != ValueType::Unknown && arg_ty != ValueType::Unknown && arg_ty != expected {
                    return Err(CheckError {
                        kind: "Type / Unit Error".into(),
                        message: format!(
                            "For '{}' in '{fn_name}', expected {expected}, but got {arg_ty}.",
                            param.name
                        ),
                        line,
                        hint: format!("Pass a matching {expected} value for '{}'.", param.name),
                    });
                }
                provided.clone()
            } else {
                param
                    .default
                    .clone()
                    .expect("missing arg must have a default checked above")
            };
            const_env.insert(param.name.clone(), arg_expr);
        }

        // Static safety check: if arguments are constants, prove they obey every `must` rule now!
        for rule_name in &sig.def.under_rules {
            if let Some(rule) = self.rules.get(rule_name) {
                for clause in &rule.clauses {
                    if let RuleClause::Must { expr, .. } = clause
                        && let Some(false) = eval_const_bool(expr, &const_env)
                    {
                        return Err(CheckError {
                            kind: "Safety Rule Violation".into(),
                            message: format!(
                                "Calling '{fn_name}' violates rule '{rule_name}' before the code even runs!"
                            ),
                            line,
                            hint: format!("Check the arguments you passed to '{fn_name}' against rule '{rule_name}'."),
                        });
                    }
                }
            }
        }

        Ok(sig.return_type.clone())
    }
}

fn param_type_to_value(pt: &ParamType) -> ValueType {
    match pt {
        ParamType::Any => ValueType::Unknown,
        ParamType::Num => ValueType::Num,
        ParamType::Text => ValueType::Text,
        ParamType::Bool => ValueType::Bool,
        ParamType::Unit(u) => ValueType::Unit(u.clone()),
        ParamType::Tensor(dims) => ValueType::Tensor(dims.clone()),
    }
}

/// Evaluates constant expressions at compile time to catch `must` violations early.
fn eval_const_bool(expr: &Expr, env: &HashMap<String, Expr>) -> Option<bool> {
    match expr {
        Expr::Bool(b) => Some(*b),
        Expr::Unary {
            op: UnaryOp::Not,
            expr,
        } => eval_const_bool(expr, env).map(|b| !b),
        Expr::Binary { left, op, right } => match op {
            BinaryOp::And => Some(eval_const_bool(left, env)? && eval_const_bool(right, env)?),
            BinaryOp::Or => Some(eval_const_bool(left, env)? || eval_const_bool(right, env)?),
            BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq | BinaryOp::Eq | BinaryOp::NotEq => {
                let l = eval_const_num(left, env)?;
                let r = eval_const_num(right, env)?;
                Some(match op {
                    BinaryOp::Lt => l < r,
                    BinaryOp::LtEq => l <= r,
                    BinaryOp::Gt => l > r,
                    BinaryOp::GtEq => l >= r,
                    BinaryOp::Eq => (l - r).abs() < f64::EPSILON,
                    BinaryOp::NotEq => (l - r).abs() >= f64::EPSILON,
                    _ => unreachable!(),
                })
            }
            _ => None,
        },
        _ => None,
    }
}

fn eval_const_num(expr: &Expr, env: &HashMap<String, Expr>) -> Option<f64> {
    match expr {
        Expr::Int(n) => Some(*n as f64),
        Expr::Float(f) => Some(*f),
        Expr::UnitNumber { value, .. } => Some(*value),
        Expr::Ident(name) => {
            // Substitute callee parameter once, then evaluate with empty env
            // so a caller variable with the same name never recurses infinitely.
            let empty = HashMap::new();
            env.get(name).and_then(|e| eval_const_num(e, &empty))
        }
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
        } => eval_const_num(expr, env).map(|v| -v),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::parse;

    fn check_src(src: &str) -> Result<CheckReport, CheckError> {
        let tokens = tokenize(src).expect("lex ok");
        let prog = parse(&tokens).expect("parse ok");
        check(&prog)
    }

    #[test]
    fn hello_example_passes_all_safety_checks() {
        let report = check_src(include_str!("../examples/hello.setu")).expect("should pass");
        assert_eq!(report.rules_checked, 1);
        assert_eq!(report.functions_checked, 2);
        assert_eq!(
            report.function_return_types.get("predict"),
            Some(&ValueType::Tensor(vec![
                ShapeDim::Fixed(32),
                ShapeDim::Fixed(64),
            ]))
        );
    }

    #[test]
    fn catches_unit_mismatch() {
        let err = check_src("x = 10 meters + 5 seconds\n").unwrap_err();
        assert_eq!(err.kind, "Unit Error");
        assert!(err.message.contains("meters"));
        assert!(err.message.contains("seconds"));
    }

    #[test]
    fn catches_tensor_shape_mismatch() {
        let src = "\
to bad_model(w [64, 10], x [32, 128]):
    give x dot w
";
        let err = check_src(src).unwrap_err();
        assert_eq!(err.kind, "Tensor Shape Error");
        assert!(err.message.contains("mismatch"));
    }

    #[test]
    fn catches_missing_allow_console_permission() {
        let err = check_src("say \"Hello\"\n").unwrap_err();
        assert_eq!(err.kind, "Permission Error");
        assert!(err.hint.contains("allow console"));
    }

    #[test]
    fn catches_no_net_rule_violation() {
        let src = "\
allow net

rule offline_only:
    no net

to bot() under offline_only:
    fetch(\"https://example.com\")
";
        let err = check_src(src).unwrap_err();
        assert_eq!(err.kind, "Safety Rule Violation");
    }

    #[test]
    fn catches_while_loop_in_fast_realtime_function() {
        let src = "\
to reflex() fast:
    while true:
        x = 1
";
        let err = check_src(src).unwrap_err();
        assert_eq!(err.kind, "Real-Time Safety Error");
    }

    #[test]
    fn catches_static_must_rule_violation_on_call() {
        let src = "\
allow console

rule safe_robot:
    must speed <= 2 mps

to move_arm(speed mps) under safe_robot:
    say \"Moving\"

move_arm(5 mps)
";
        let err = check_src(src).unwrap_err();
        assert_eq!(err.kind, "Safety Rule Violation");
        assert!(err.message.contains("safe_robot"));
    }

    #[test]
    fn drone_autopilot_example_passes_all_checks() {
        let report = check_src(include_str!("../examples/drone_autopilot.setu")).expect("should pass");
        assert_eq!(report.rules_checked, 1);
        assert_eq!(report.functions_checked, 3);
    }

    #[test]
    fn setuml_studio_example_passes_all_checks() {
        let report = check_src(include_str!("../examples/setuml_studio.setu")).expect("should pass");
        assert_eq!(report.rules_checked, 2);
        assert_eq!(report.functions_checked, 2);
        assert_eq!(report.tests_checked, 1);
    }

    #[test]
    fn catches_unknown_interpolated_variable() {
        let err = check_src("allow console\nsay \"Hi {ghost}\"\n").unwrap_err();
        assert_eq!(err.kind, "Name Error");
        assert!(err.message.contains("ghost"));
    }

    #[test]
    fn python_powers_example_passes_all_checks() {
        let report = check_src(include_str!("../examples/python_powers.setu")).expect("should pass");
        assert_eq!(report.functions_checked, 1);
        assert_eq!(report.tests_checked, 1);
    }
}
