use std::collections::HashMap;
use std::fmt::Write as _;

use crate::ast::{
    BinaryOp, Expr, FunctionDef, Item, ParamType, Program, RuleClause, RuleDef, Stmt, Target,
    TestDef, TextPart, UnaryOp, split_interpolated_text,
};
use crate::checker::{CheckReport, ValueType};

#[derive(Debug, Clone, PartialEq)]
enum CType {
    Num,
    Unit(String),
    Text,
    Bool,
    Tensor,
    List,
    Dict,
    Void,
}

impl CType {
    fn c_decl(&self) -> &'static str {
        match self {
            CType::Num | CType::Unit(_) => "double",
            CType::Text => "const char*",
            CType::Bool => "bool",
            CType::Tensor => "SetuTensor",
            CType::List => "SetuList",
            CType::Dict => "SetuDict",
            CType::Void => "void",
        }
    }
}

/// Generates clean, fast C99 code from a verified Setu AST (`Program` + `CheckReport`).
pub fn generate_c(program: &Program, report: &CheckReport) -> String {
    let mut cgen = CGenerator::new(program, report, false);
    cgen.generate()
}

/// Generates a C99 test runner executable for all `test "...":` blocks in the program.
pub fn generate_test_c(program: &Program, report: &CheckReport) -> String {
    let mut cgen = CGenerator::new(program, report, true);
    cgen.generate()
}

struct CGenerator<'a> {
    program: &'a Program,
    rules: HashMap<String, RuleDef>,
    functions: HashMap<String, FunctionDef>,
    func_returns: HashMap<String, CType>,
    out: String,
    pending_stmts: Vec<String>,
    loop_counter: usize,
    is_test_mode: bool,
}

impl<'a> CGenerator<'a> {
    fn new(program: &'a Program, report: &'a CheckReport, is_test_mode: bool) -> Self {
        let mut rules = HashMap::new();
        let mut functions = HashMap::new();
        for item in &program.items {
            match item {
                Item::Rule(r) => {
                    rules.insert(r.name.clone(), r.clone());
                }
                Item::Function(f) => {
                    functions.insert(f.name.clone(), f.clone());
                }
                _ => {}
            }
        }

        let mut func_returns = HashMap::new();
        for (name, vty) in &report.function_return_types {
            func_returns.insert(name.clone(), value_type_to_c(vty));
        }

        Self {
            program,
            rules,
            functions,
            func_returns,
            out: String::new(),
            pending_stmts: Vec::new(),
            loop_counter: 0,
            is_test_mode,
        }
    }

    fn next_id(&mut self) -> usize {
        let id = self.loop_counter;
        self.loop_counter += 1;
        id
    }

    fn generate(&mut self) -> String {
        self.emit_preamble();

        // Forward declarations for all Setu functions
        let functions: Vec<FunctionDef> = self
            .program
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Function(f) => Some(f.clone()),
                _ => None,
            })
            .collect();

        if !functions.is_empty() {
            self.out.push_str("/* --- Setu Function Prototypes --- */\n");
            for f in &functions {
                let sig = self.format_fn_signature(f);
                let _ = writeln!(self.out, "{sig};");
            }
            self.out.push('\n');
        }

        // Function definitions
        for f in &functions {
            self.emit_function(f);
        }

        if self.is_test_mode {
            let tests: Vec<TestDef> = self
                .program
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Test(t) => Some(t.clone()),
                    _ => None,
                })
                .collect();

            for (i, t) in tests.iter().enumerate() {
                let _ = writeln!(self.out, "static bool setu_test_{i}(void) {{");
                let mut test_vars: HashMap<String, CType> = HashMap::new();
                for stmt in &t.body {
                    self.emit_stmt(stmt, &mut test_vars, 1);
                }
                self.out.push_str("    return true;\n}\n\n");
            }

            self.out.push_str("int main(void) {\n");
            self.out.push_str("    int _passed = 0, _failed = 0;\n");
            for (i, t) in tests.iter().enumerate() {
                let escaped = escape_c_string(&t.name);
                let _ = writeln!(
                    self.out,
                    "    if (setu_test_{i}()) {{\n        printf(\"  PASS: {escaped}\\n\");\n        _passed++;\n    }} else {{\n        printf(\"  FAIL: {escaped}\\n\");\n        _failed++;\n    }}"
                );
            }
            self.out.push_str(
                "    printf(\"\\nSetu tests: %d passed, %d failed\\n\", _passed, _failed);\n",
            );
            self.out.push_str("    return _failed > 0 ? 1 : 0;\n");
            self.out.push_str("}\n");
            return self.out.clone();
        }

        // Main entry point from top-level statements
        self.out.push_str("int main(void) {\n");
        let mut main_vars: HashMap<String, CType> = HashMap::new();
        let top_stmts: Vec<Stmt> = self
            .program
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Stmt(s) => Some(s.clone()),
                _ => None,
            })
            .collect();

        for stmt in &top_stmts {
            self.emit_stmt(stmt, &mut main_vars, 1);
        }

        self.out.push_str("    return 0;\n");
        self.out.push_str("}\n");

        self.out.clone()
    }

    fn emit_preamble(&mut self) {
        self.out.push_str(
            r#"/* Generated automatically by the Setu Compiler (v0.1 -> Native C99) */
#include <stdio.h>
#include <stdlib.h>
#include <stdbool.h>
#include <string.h>
#include <stdarg.h>
#include <ctype.h>
#include <math.h>

typedef struct {
    int rows;
    int cols;
    double* data;
} SetuTensor;

typedef struct {
    int len;
    int cap;
    double* data;
} SetuList;

typedef struct {
    int len;
    int cap;
    const char** keys;
    double* vals;
} SetuDict;

static SetuTensor setu_tensor_fill(int rows, int cols, double val) {
    SetuTensor t;
    t.rows = rows;
    t.cols = cols;
    size_t n = (size_t)rows * (size_t)cols;
    t.data = (double*)malloc(n * sizeof(double));
    if (!t.data) {
        fprintf(stderr, "Runtime Error: out of memory allocating tensor [%d, %d]\n", rows, cols);
        exit(1);
    }
    for (size_t i = 0; i < n; i++) {
        t.data[i] = val;
    }
    return t;
}

static SetuTensor setu_tensor_dot(SetuTensor a, SetuTensor b) {
    if (a.cols != b.rows) {
        fprintf(stderr, "Runtime Error: tensor shape mismatch [%d, %d] dot [%d, %d]\n",
                a.rows, a.cols, b.rows, b.cols);
        exit(1);
    }
    SetuTensor out = setu_tensor_fill(a.rows, b.cols, 0.0);
    for (int i = 0; i < a.rows; i++) {
        for (int k = 0; k < a.cols; k++) {
            double aik = a.data[i * a.cols + k];
            for (int j = 0; j < b.cols; j++) {
                out.data[i * b.cols + j] += aik * b.data[k * b.cols + j];
            }
        }
    }
    return out;
}

static SetuTensor setu_tensor_add(SetuTensor a, SetuTensor b, double sign) {
    SetuTensor out = setu_tensor_fill(a.rows, a.cols, 0.0);
    size_t n = (size_t)a.rows * (size_t)a.cols;
    for (size_t i = 0; i < n; i++) {
        out.data[i] = a.data[i] + sign * b.data[i];
    }
    return out;
}

static SetuTensor setu_tensor_scale(SetuTensor a, double s) {
    SetuTensor out = setu_tensor_fill(a.rows, a.cols, 0.0);
    size_t n = (size_t)a.rows * (size_t)a.cols;
    for (size_t i = 0; i < n; i++) {
        out.data[i] = a.data[i] * s;
    }
    return out;
}

static SetuTensor setu_tensor_mul_elem(SetuTensor a, SetuTensor b) {
    SetuTensor out = setu_tensor_fill(a.rows, a.cols, 0.0);
    size_t n = (size_t)a.rows * (size_t)a.cols;
    for (size_t i = 0; i < n; i++) {
        out.data[i] = a.data[i] * b.data[i];
    }
    return out;
}

static SetuTensor setu_tensor_transpose(SetuTensor t) {
    SetuTensor out = setu_tensor_fill(t.cols, t.rows, 0.0);
    for (int i = 0; i < t.rows; i++) {
        for (int j = 0; j < t.cols; j++) {
            out.data[j * t.rows + i] = t.data[i * t.cols + j];
        }
    }
    return out;
}

static double setu_tensor_get(SetuTensor t, int row, int col) {
    if (row < 0 || row >= t.rows || col < 0 || col >= t.cols) {
        fprintf(stderr, "Runtime Error: tensor index (%d, %d) out of bounds for [%d, %d]\n",
                row, col, t.rows, t.cols);
        exit(1);
    }
    return t.data[row * t.cols + col];
}

static void setu_tensor_set(SetuTensor t, int row, int col, double val) {
    if (row < 0 || row >= t.rows || col < 0 || col >= t.cols) {
        fprintf(stderr, "Runtime Error: tensor index (%d, %d) out of bounds for [%d, %d]\n",
                row, col, t.rows, t.cols);
        exit(1);
    }
    t.data[row * t.cols + col] = val;
}

static void setu_tensor_print(SetuTensor t) {
    printf("[Tensor %dx%d: ", t.rows, t.cols);
    int total = t.rows * t.cols;
    int preview = total < 6 ? total : 6;
    for (int i = 0; i < preview; i++) {
        printf("%g", t.data[i]);
        if (i + 1 < preview) printf(", ");
    }
    if (total > preview) printf(", ...");
    printf("]\n");
}

static double setu_tensor_mean(SetuTensor t) {
    int total = t.rows * t.cols;
    if (total == 0) return 0.0;
    double sum = 0.0;
    for (int i = 0; i < total; i++) {
        sum += t.data[i];
    }
    return sum / (double)total;
}

static SetuList setu_list_from(int len, ...) {
    SetuList list;
    list.len = len;
    list.cap = len > 4 ? len : 4;
    list.data = (double*)malloc((size_t)list.cap * sizeof(double));
    va_list args;
    va_start(args, len);
    for (int i = 0; i < len; i++) {
        list.data[i] = va_arg(args, double);
    }
    va_end(args);
    return list;
}

static void setu_list_append(SetuList* list, double val) {
    if (list->len >= list->cap) {
        list->cap = list->cap > 0 ? list->cap * 2 : 4;
        list->data = (double*)realloc(list->data, (size_t)list->cap * sizeof(double));
    }
    list->data[list->len++] = val;
}

static double setu_list_sum(SetuList list) {
    double total = 0.0;
    for (int i = 0; i < list.len; i++) total += list.data[i];
    return total;
}

static void setu_list_print(SetuList list) {
    printf("[");
    for (int i = 0; i < list.len; i++) {
        printf("%g", list.data[i]);
        if (i + 1 < list.len) printf(", ");
    }
    printf("]\n");
}

static SetuList setu_range(double start, double end) {
    SetuList list = setu_list_from(0);
    for (long long i = (long long)start; i < (long long)end; i++) {
        setu_list_append(&list, (double)i);
    }
    return list;
}

static SetuDict setu_dict_from(int len, ...) {
    SetuDict d;
    d.len = 0;
    d.cap = len > 4 ? len * 2 : 8;
    d.keys = (const char**)malloc((size_t)d.cap * sizeof(const char*));
    d.vals = (double*)malloc((size_t)d.cap * sizeof(double));
    va_list args;
    va_start(args, len);
    for (int i = 0; i < len; i++) {
        const char* k = va_arg(args, const char*);
        double v = va_arg(args, double);
        d.keys[d.len] = k;
        d.vals[d.len] = v;
        d.len++;
    }
    va_end(args);
    return d;
}

static void setu_dict_set(SetuDict* d, const char* key, double val) {
    for (int i = 0; i < d->len; i++) {
        if (strcmp(d->keys[i], key) == 0) {
            d->vals[i] = val;
            return;
        }
    }
    if (d->len >= d->cap) {
        d->cap = d->cap > 0 ? d->cap * 2 : 8;
        d->keys = (const char**)realloc(d->keys, (size_t)d->cap * sizeof(const char*));
        d->vals = (double*)realloc(d->vals, (size_t)d->cap * sizeof(double));
    }
    d->keys[d->len] = key;
    d->vals[d->len] = val;
    d->len++;
}

static double setu_dict_get(SetuDict d, const char* key) {
    for (int i = 0; i < d.len; i++) {
        if (strcmp(d.keys[i], key) == 0) return d.vals[i];
    }
    fprintf(stderr, "Key Error: key '%s' not found in dictionary\n", key);
    exit(1);
}

static bool setu_dict_has(SetuDict d, const char* key) {
    for (int i = 0; i < d.len; i++) {
        if (strcmp(d.keys[i], key) == 0) return true;
    }
    return false;
}

static void setu_dict_print(SetuDict d) {
    printf("{");
    for (int i = 0; i < d.len; i++) {
        printf("\"%s\": %g", d.keys[i], d.vals[i]);
        if (i + 1 < d.len) printf(", ");
    }
    printf("}\n");
}

static const char* setu_str_upper(const char* s) {
    size_t len = strlen(s);
    char* buf = (char*)malloc(len + 1);
    for (size_t i = 0; i <= len; i++) buf[i] = (char)toupper((unsigned char)s[i]);
    return buf;
}

static const char* setu_str_lower(const char* s) {
    size_t len = strlen(s);
    char* buf = (char*)malloc(len + 1);
    for (size_t i = 0; i <= len; i++) buf[i] = (char)tolower((unsigned char)s[i]);
    return buf;
}

static bool setu_str_contains(const char* s, const char* sub) {
    return strstr(s, sub) != NULL;
}

static const char* setu_str_concat(const char* a, const char* b) {
    size_t la = strlen(a), lb = strlen(b);
    char* buf = (char*)malloc(la + lb + 1);
    memcpy(buf, a, la);
    memcpy(buf + la, b, lb + 1);
    return buf;
}

static const char* setu_to_text(double v) {
    char* buf = (char*)malloc(64);
    snprintf(buf, 64, "%.4g", v);
    return buf;
}

static const char* setu_bool_to_text(bool b) {
    return b ? "true" : "false";
}

static const char* setu_read_file(const char* path) {
    FILE* f = fopen(path, "rb");
    if (!f) {
        fprintf(stderr, "File Error: could not open '%s' for reading\n", path);
        exit(1);
    }
    fseek(f, 0, SEEK_END);
    long sz = ftell(f);
    fseek(f, 0, SEEK_SET);
    char* buf = (char*)malloc((size_t)(sz > 0 ? sz : 0) + 1);
    if (sz > 0) {
        size_t read_bytes = fread(buf, 1, (size_t)sz, f);
        buf[read_bytes] = '\0';
    } else {
        buf[0] = '\0';
    }
    fclose(f);
    return buf;
}

static bool setu_write_file(const char* path, const char* content) {
    FILE* f = fopen(path, "wb");
    if (!f) {
        fprintf(stderr, "File Error: could not open '%s' for writing\n", path);
        exit(1);
    }
    size_t len = strlen(content);
    size_t written = fwrite(content, 1, len, f);
    fclose(f);
    return written == len;
}

static void setu_send_motor(double target, double speed) {
    printf("[MOTOR] Moving to %.2f m at %.2f mps\n", target, speed);
}

"#,
        );
    }

    fn format_fn_signature(&self, func: &FunctionDef) -> String {
        let ret_ty = self
            .func_returns
            .get(&func.name)
            .cloned()
            .unwrap_or(CType::Void);
        let c_name = safe_c_fn_name(&func.name);
        let params_str = if func.params.is_empty() {
            "void".to_string()
        } else {
            func.params
                .iter()
                .map(|p| {
                    let pt = param_to_c_type(&p.param_type);
                    format!("{} {}", pt.c_decl(), safe_c_ident(&p.name))
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!("{} {c_name}({params_str})", ret_ty.c_decl())
    }

    fn emit_function(&mut self, func: &FunctionDef) {
        let target_label = match &func.target {
            Some(Target::Robot) => "ROBOT",
            Some(Target::Gpu) => "GPU (CPU fallback in v0.1)",
            Some(Target::Cloud) => "CLOUD",
            Some(Target::Edge) => "EDGE",
            Some(Target::Custom(s)) => s.as_str(),
            None => "CPU",
        };
        let _ = writeln!(
            self.out,
            "/* [TARGET: {target_label}]{} */",
            if func.is_fast { " [FAST REALTIME]" } else { "" }
        );
        let sig = self.format_fn_signature(func);
        let _ = writeln!(self.out, "{sig} {{");

        let mut vars: HashMap<String, CType> = HashMap::new();
        for p in &func.params {
            vars.insert(p.name.clone(), param_to_c_type(&p.param_type));
        }

        // Inject automatic runtime safety checks for every `must` clause in attached `rule`s!
        for rule_name in &func.under_rules {
            if let Some(rule) = self.rules.get(rule_name).cloned() {
                for clause in &rule.clauses {
                    if let RuleClause::Must { expr, .. } = clause {
                        let (cond_c, _) = self.emit_expr(expr, &vars);
                        let _ = writeln!(
                            self.out,
                            "    if (!({cond_c})) {{\n        fprintf(stderr, \"SAFETY RULE VIOLATION in '{}' (rule '{rule_name}')\\n\");\n        exit(1);\n    }}",
                            func.name
                        );
                    }
                }
            }
        }

        for stmt in &func.body {
            self.emit_stmt(stmt, &mut vars, 1);
        }

        self.out.push_str("}\n\n");
    }

    fn flush_pending(&mut self, pad: &str) {
        for s in self.pending_stmts.drain(..) {
            for line in s.lines() {
                let _ = writeln!(self.out, "{pad}{line}");
            }
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt, vars: &mut HashMap<String, CType>, indent: usize) {
        let pad = "    ".repeat(indent);
        match stmt {
            Stmt::Assign { name, value, .. } => {
                let (expr_c, cty) = self.emit_expr(value, vars);
                self.flush_pending(&pad);
                let cname = safe_c_ident(name);
                if vars.contains_key(name) {
                    let _ = writeln!(self.out, "{pad}{cname} = {expr_c};");
                } else {
                    vars.insert(name.clone(), cty.clone());
                    let _ = writeln!(self.out, "{pad}{} {cname} = {expr_c};", cty.c_decl());
                }
            }
            Stmt::IndexAssign {
                object,
                index,
                value,
                ..
            } => {
                let (idx_c, _) = self.emit_expr(index, vars);
                let (val_c, _) = self.emit_expr(value, vars);
                self.flush_pending(&pad);
                let cname = safe_c_ident(object);
                if vars.get(object) == Some(&CType::Dict) {
                    let _ = writeln!(self.out, "{pad}setu_dict_set(&{cname}, {idx_c}, (double)({val_c}));");
                } else {
                    let _ = writeln!(self.out, "{pad}{cname}.data[(int)({idx_c})] = (double)({val_c});");
                }
            }
            Stmt::Say { expr, .. } => {
                let (expr_c, cty) = self.emit_expr(expr, vars);
                self.flush_pending(&pad);
                match cty {
                    CType::Text => {
                        let _ = writeln!(self.out, "{pad}printf(\"%s\\n\", {expr_c});");
                    }
                    CType::Num => {
                        let _ = writeln!(self.out, "{pad}printf(\"%g\\n\", (double)({expr_c}));");
                    }
                    CType::Unit(u) => {
                        let _ = writeln!(
                            self.out,
                            "{pad}printf(\"%g {}\\n\", (double)({expr_c}));",
                            escape_c_string(&u)
                        );
                    }
                    CType::Bool => {
                        let _ = writeln!(
                            self.out,
                            "{pad}printf(\"%s\\n\", ({expr_c}) ? \"true\" : \"false\");"
                        );
                    }
                    CType::Tensor => {
                        let _ = writeln!(self.out, "{pad}setu_tensor_print({expr_c});");
                    }
                    CType::List => {
                        let _ = writeln!(self.out, "{pad}setu_list_print({expr_c});");
                    }
                    CType::Dict => {
                        let _ = writeln!(self.out, "{pad}setu_dict_print({expr_c});");
                    }
                    CType::Void => {
                        let _ = writeln!(self.out, "{pad}printf(\"(value)\\n\");");
                    }
                }
            }
            Stmt::Stop { expr, .. } => {
                let (expr_c, _) = self.emit_expr(expr, vars);
                let _ = writeln!(
                    self.out,
                    "{pad}fprintf(stderr, \"STOP: %s\\n\", {expr_c});"
                );
                let _ = writeln!(self.out, "{pad}exit(1);");
            }
            Stmt::Give { expr, .. } => {
                if let Some(e) = expr {
                    let (expr_c, _) = self.emit_expr(e, vars);
                    self.flush_pending(&pad);
                    let _ = writeln!(self.out, "{pad}return {expr_c};");
                } else {
                    let _ = writeln!(self.out, "{pad}return;");
                }
            }
            Stmt::If {
                branches,
                else_body,
                ..
            } => {
                for (i, (cond, body)) in branches.iter().enumerate() {
                    let (cond_c, _) = self.emit_expr(cond, vars);
                    if i == 0 {
                        let _ = writeln!(self.out, "{pad}if ({cond_c}) {{");
                    } else {
                        let _ = writeln!(self.out, "{pad}}} else if ({cond_c}) {{");
                    }
                    let mut branch_vars = vars.clone();
                    for s in body {
                        self.emit_stmt(s, &mut branch_vars, indent + 1);
                    }
                }
                if let Some(body) = else_body {
                    let _ = writeln!(self.out, "{pad}}} else {{");
                    let mut else_vars = vars.clone();
                    for s in body {
                        self.emit_stmt(s, &mut else_vars, indent + 1);
                    }
                }
                let _ = writeln!(self.out, "{pad}}}");
            }
            Stmt::While { cond, body, .. } => {
                let (cond_c, _) = self.emit_expr(cond, vars);
                let _ = writeln!(self.out, "{pad}while ({cond_c}) {{");
                let mut loop_vars = vars.clone();
                for s in body {
                    self.emit_stmt(s, &mut loop_vars, indent + 1);
                }
                let _ = writeln!(self.out, "{pad}}}");
            }
            Stmt::Repeat { count, body, .. } => {
                let (count_c, _) = self.emit_expr(count, vars);
                let id = self.next_id();
                let _ = writeln!(
                    self.out,
                    "{pad}for (long long _rep_{id} = 0; _rep_{id} < (long long)({count_c}); _rep_{id}++) {{"
                );
                let mut loop_vars = vars.clone();
                for s in body {
                    self.emit_stmt(s, &mut loop_vars, indent + 1);
                }
                let _ = writeln!(self.out, "{pad}}}");
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                let (iter_c, _) = self.emit_expr(iter, vars);
                self.flush_pending(&pad);
                let id = self.next_id();
                let cname = safe_c_ident(var);
                let _ = writeln!(self.out, "{pad}SetuList _list_{id} = {iter_c};");
                let _ = writeln!(
                    self.out,
                    "{pad}for (int _idx_{id} = 0; _idx_{id} < _list_{id}.len; _idx_{id}++) {{"
                );
                let _ = writeln!(
                    self.out,
                    "{pad}    double {cname} = _list_{id}.data[_idx_{id}];"
                );
                let mut loop_vars = vars.clone();
                loop_vars.insert(var.clone(), CType::Num);
                for s in body {
                    self.emit_stmt(s, &mut loop_vars, indent + 1);
                }
                let _ = writeln!(self.out, "{pad}}}");
            }
            Stmt::Goal { description, .. } => {
                let _ = writeln!(
                    self.out,
                    "{pad}/* GOAL (v0.1 verified spec): {} */",
                    escape_c_string(description)
                );
            }
            Stmt::Must { expr, line } => {
                let (cond_c, _) = self.emit_expr(expr, vars);
                if self.is_test_mode {
                    let _ = writeln!(
                        self.out,
                        "{pad}if (!({cond_c})) {{\n{pad}    fprintf(stderr, \"    Assertion failed on line {line}\\n\");\n{pad}    return false;\n{pad}}}"
                    );
                } else {
                    let _ = writeln!(
                        self.out,
                        "{pad}if (!({cond_c})) {{\n{pad}    fprintf(stderr, \"SAFETY RULE VIOLATION on line {line}\\n\");\n{pad}    exit(1);\n{pad}}}"
                    );
                }
            }
            Stmt::Expr { expr, .. } => {
                let (expr_c, _) = self.emit_expr(expr, vars);
                self.flush_pending(&pad);
                let _ = writeln!(self.out, "{pad}{expr_c};");
            }
        }
    }

    fn emit_expr(&mut self, expr: &Expr, vars: &HashMap<String, CType>) -> (String, CType) {
        match expr {
            Expr::Int(n) => (format!("{n}.0"), CType::Num),
            Expr::Float(f) => {
                let s = format!("{f}");
                if s.contains('.') {
                    (s, CType::Num)
                } else {
                    (format!("{s}.0"), CType::Num)
                }
            }
            Expr::UnitNumber { value, unit } => {
                let s = format!("{value}");
                let num = if s.contains('.') { s } else { format!("{s}.0") };
                (num, CType::Unit(unit.clone()))
            }
            Expr::Text(s) => {
                let parts = split_interpolated_text(s);
                if parts.len() == 1
                    && let TextPart::Literal(lit) = &parts[0]
                {
                    return (format!("\"{}\"", escape_c_string(lit)), CType::Text);
                }
                let mut acc: Option<String> = None;
                for part in parts {
                    let chunk = match part {
                        TextPart::Literal(lit) => format!("\"{}\"", escape_c_string(&lit)),
                        TextPart::Var(name) => {
                            let cname = safe_c_ident(&name);
                            match vars.get(&name) {
                                Some(CType::Text) => cname,
                                Some(CType::Bool) => format!("setu_bool_to_text({cname})"),
                                Some(CType::Unit(u)) => format!(
                                    "setu_str_concat(setu_to_text((double)({cname})), \" {}\")",
                                    escape_c_string(u)
                                ),
                                _ => format!("setu_to_text((double)({cname}))"),
                            }
                        }
                    };
                    acc = Some(match acc {
                        None => chunk,
                        Some(prev) => format!("setu_str_concat({prev}, {chunk})"),
                    });
                }
                (acc.unwrap_or_else(|| "\"\"".to_string()), CType::Text)
            }
            Expr::Bool(b) => (if *b { "true" } else { "false" }.to_string(), CType::Bool),
            Expr::Ident(name) => {
                let ty = vars.get(name).cloned().unwrap_or(CType::Num);
                (safe_c_ident(name), ty)
            }
            Expr::List(items) => {
                let args: Vec<String> = items
                    .iter()
                    .map(|it| format!("(double)({})", self.emit_expr(it, vars).0))
                    .collect();
                if args.is_empty() {
                    ("setu_list_from(0)".to_string(), CType::List)
                } else {
                    (
                        format!("setu_list_from({}, {})", args.len(), args.join(", ")),
                        CType::List,
                    )
                }
            }
            Expr::ListComp {
                expr,
                var,
                iter,
                cond,
            } => {
                let id = self.next_id();
                let (iter_c, _) = self.emit_expr(iter, vars);
                let mut comp_vars = vars.clone();
                comp_vars.insert(var.clone(), CType::Num);
                let (val_c, _) = self.emit_expr(expr, &comp_vars);
                let cond_check = if let Some(c) = cond {
                    let (cc, _) = self.emit_expr(c, &comp_vars);
                    format!("if ({cc}) ")
                } else {
                    String::new()
                };
                let cname = safe_c_ident(var);
                let block = format!(
                    "SetuList _comp_{id} = setu_list_from(0);\n\
                     SetuList _citer_{id} = {iter_c};\n\
                     for (int _ci_{id} = 0; _ci_{id} < _citer_{id}.len; _ci_{id}++) {{\n\
                         double {cname} = _citer_{id}.data[_ci_{id}];\n\
                         {cond_check}setu_list_append(&_comp_{id}, (double)({val_c}));\n\
                     }}"
                );
                self.pending_stmts.push(block);
                (format!("_comp_{id}"), CType::List)
            }
            Expr::Dict(entries) => {
                if entries.is_empty() {
                    ("setu_dict_from(0)".to_string(), CType::Dict)
                } else {
                    let mut args = Vec::new();
                    for (k, v) in entries {
                        let (kc, _) = self.emit_expr(k, vars);
                        let (vc, _) = self.emit_expr(v, vars);
                        args.push(kc);
                        args.push(format!("(double)({vc})"));
                    }
                    (
                        format!("setu_dict_from({}, {})", entries.len(), args.join(", ")),
                        CType::Dict,
                    )
                }
            }
            Expr::Unary { op, expr } => {
                let (inner, ty) = self.emit_expr(expr, vars);
                match op {
                    UnaryOp::Neg => (format!("(-({inner}))"), ty),
                    UnaryOp::Not => (format!("(!({inner}))"), CType::Bool),
                }
            }
            Expr::Binary { left, op, right } => {
                let (lc, lt) = self.emit_expr(left, vars);
                let (rc, rt) = self.emit_expr(right, vars);
                match op {
                    BinaryOp::DotMul => (format!("setu_tensor_dot({lc}, {rc})"), CType::Tensor),
                    BinaryOp::Add if lt == CType::Text && rt == CType::Text => {
                        (format!("setu_str_concat({lc}, {rc})"), CType::Text)
                    }
                    BinaryOp::Add if lt == CType::Tensor && rt == CType::Tensor => {
                        (format!("setu_tensor_add({lc}, {rc}, 1.0)"), CType::Tensor)
                    }
                    BinaryOp::Sub if lt == CType::Tensor && rt == CType::Tensor => {
                        (format!("setu_tensor_add({lc}, {rc}, -1.0)"), CType::Tensor)
                    }
                    BinaryOp::Mul if lt == CType::Tensor && rt == CType::Tensor => {
                        (format!("setu_tensor_mul_elem({lc}, {rc})"), CType::Tensor)
                    }
                    BinaryOp::Mul if lt == CType::Tensor => {
                        (format!("setu_tensor_scale({lc}, {rc})"), CType::Tensor)
                    }
                    BinaryOp::Mul if rt == CType::Tensor => {
                        (format!("setu_tensor_scale({rc}, {lc})"), CType::Tensor)
                    }
                    BinaryOp::Div if lt == CType::Tensor => {
                        (format!("setu_tensor_scale({lc}, 1.0 / ({rc}))"), CType::Tensor)
                    }
                    BinaryOp::Eq if lt == CType::Text && rt == CType::Text => {
                        (format!("(strcmp({lc}, {rc}) == 0)"), CType::Bool)
                    }
                    BinaryOp::NotEq if lt == CType::Text && rt == CType::Text => {
                        (format!("(strcmp({lc}, {rc}) != 0)"), CType::Bool)
                    }
                    BinaryOp::Mod => (
                        format!("((double)((long long)({lc}) % (long long)({rc})))"),
                        CType::Num,
                    ),
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                        let sym = match op {
                            BinaryOp::Add => "+",
                            BinaryOp::Sub => "-",
                            BinaryOp::Mul => "*",
                            BinaryOp::Div => "/",
                            _ => unreachable!(),
                        };
                        let res_ty = match (&lt, &rt, op) {
                            (CType::Unit(u), CType::Unit(_), BinaryOp::Div) => {
                                if u == "meters" {
                                    // simple ratio or unit division
                                    CType::Num
                                } else {
                                    CType::Num
                                }
                            }
                            (CType::Unit(u), _, _) | (_, CType::Unit(u), _) => CType::Unit(u.clone()),
                            _ => CType::Num,
                        };
                        (format!("(({lc}) {sym} ({rc}))"), res_ty)
                    }
                    BinaryOp::Eq
                    | BinaryOp::NotEq
                    | BinaryOp::Lt
                    | BinaryOp::LtEq
                    | BinaryOp::Gt
                    | BinaryOp::GtEq => {
                        let sym = match op {
                            BinaryOp::Eq => "==",
                            BinaryOp::NotEq => "!=",
                            BinaryOp::Lt => "<",
                            BinaryOp::LtEq => "<=",
                            BinaryOp::Gt => ">",
                            BinaryOp::GtEq => ">=",
                            _ => unreachable!(),
                        };
                        (format!("(({lc}) {sym} ({rc}))"), CType::Bool)
                    }
                    BinaryOp::And => (format!("(({lc}) && ({rc}))"), CType::Bool),
                    BinaryOp::Or => (format!("(({lc}) || ({rc}))"), CType::Bool),
                }
            }
            Expr::Call { callee, args } => {
                if let Expr::Field { object, name } = callee.as_ref() {
                    let (obj_c, obj_ty) = self.emit_expr(object, vars);
                    let arg_strs: Vec<String> = args
                        .iter()
                        .map(|a| self.emit_expr(a, vars).0)
                        .collect();
                    return match (obj_ty, name.as_str()) {
                        (CType::List, "append") => (
                            format!("setu_list_append(&{obj_c}, (double)({}))", arg_strs[0]),
                            CType::Void,
                        ),
                        (CType::List, "sum") => (format!("setu_list_sum({obj_c})"), CType::Num),
                        (CType::Text, "upper") => (format!("setu_str_upper({obj_c})"), CType::Text),
                        (CType::Text, "lower") => (format!("setu_str_lower({obj_c})"), CType::Text),
                        (CType::Text, "contains") => (
                            format!("setu_str_contains({obj_c}, {})", arg_strs[0]),
                            CType::Bool,
                        ),
                        (CType::Dict, "has") => (
                            format!("setu_dict_has({obj_c}, {})", arg_strs[0]),
                            CType::Bool,
                        ),
                        _ => ("0.0".to_string(), CType::Num),
                    };
                }

                let Expr::Ident(fn_name) = callee.as_ref() else {
                    return ("0.0".to_string(), CType::Num);
                };
                let arg_pairs: Vec<(String, CType)> = args
                    .iter()
                    .map(|a| self.emit_expr(a, vars))
                    .collect();
                let arg_strs: Vec<String> = arg_pairs.iter().map(|(s, _)| s.clone()).collect();
                match fn_name.as_str() {
                    "range" => {
                        if arg_strs.len() == 1 {
                            (format!("setu_range(0.0, {})", arg_strs[0]), CType::List)
                        } else {
                            (
                                format!("setu_range({}, {})", arg_strs[0], arg_strs[1]),
                                CType::List,
                            )
                        }
                    }
                    "len" => match &arg_pairs[0].1 {
                        CType::Text => (format!("((double)strlen({}))", arg_strs[0]), CType::Num),
                        CType::Tensor => (
                            format!("((double)({}.rows * {}.cols))", arg_strs[0], arg_strs[0]),
                            CType::Num,
                        ),
                        _ => (format!("((double){}.len)", arg_strs[0]), CType::Num),
                    },
                    "sum" => (format!("setu_list_sum({})", arg_strs[0]), CType::Num),
                    "abs" => (format!("fabs((double)({}))", arg_strs[0]), arg_pairs[0].1.clone()),
                    "round" => (format!("round((double)({}))", arg_strs[0]), arg_pairs[0].1.clone()),
                    "min" => (
                        format!("fmin((double)({}), (double)({}))", arg_strs[0], arg_strs[1]),
                        arg_pairs[0].1.clone(),
                    ),
                    "max" => (
                        format!("fmax((double)({}), (double)({}))", arg_strs[0], arg_strs[1]),
                        arg_pairs[0].1.clone(),
                    ),
                    "zeros" => (
                        format!("setu_tensor_fill((int)({}), (int)({}), 0.0)", arg_strs[0], arg_strs[1]),
                        CType::Tensor,
                    ),
                    "ones" => (
                        format!("setu_tensor_fill((int)({}), (int)({}), 1.0)", arg_strs[0], arg_strs[1]),
                        CType::Tensor,
                    ),
                    "fill" => (
                        format!(
                            "setu_tensor_fill((int)({}), (int)({}), {})",
                            arg_strs[0], arg_strs[1], arg_strs[2]
                        ),
                        CType::Tensor,
                    ),
                    "tensor_mean" => (format!("setu_tensor_mean({})", arg_strs[0]), CType::Num),
                    "transpose" => (format!("setu_tensor_transpose({})", arg_strs[0]), CType::Tensor),
                    "tensor_get" => (
                        format!(
                            "setu_tensor_get({}, (int)({}), (int)({}))",
                            arg_strs[0], arg_strs[1], arg_strs[2]
                        ),
                        CType::Num,
                    ),
                    "tensor_set" => (
                        format!(
                            "setu_tensor_set({}, (int)({}), (int)({}), {})",
                            arg_strs[0], arg_strs[1], arg_strs[2], arg_strs[3]
                        ),
                        CType::Void,
                    ),
                    "to_text" => {
                        let (val_c, val_ty) = self.emit_expr(&args[0], vars);
                        match val_ty {
                            CType::Text => (val_c, CType::Text),
                            CType::Bool => (format!("setu_bool_to_text({val_c})"), CType::Text),
                            _ => (format!("setu_to_text((double)({val_c}))"), CType::Text),
                        }
                    }
                    "read_file" => (format!("setu_read_file({})", arg_strs[0]), CType::Text),
                    "write_file" => (
                        format!("setu_write_file({}, {})", arg_strs[0], arg_strs[1]),
                        CType::Bool,
                    ),
                    "send_motor" | "move_motor" => (
                        format!(
                            "setu_send_motor({}, {})",
                            arg_strs.first().map(String::as_str).unwrap_or("0.0"),
                            arg_strs.get(1).map(String::as_str).unwrap_or("0.0")
                        ),
                        CType::Void,
                    ),
                    _ => {
                        let mut full_args = arg_strs;
                        if let Some(fdef) = self.functions.get(fn_name).cloned() {
                            for param in fdef.params.iter().skip(full_args.len()) {
                                if let Some(def_expr) = &param.default {
                                    let (def_c, _) = self.emit_expr(def_expr, vars);
                                    full_args.push(def_c);
                                }
                            }
                        }
                        let ret_ty = self
                            .func_returns
                            .get(fn_name)
                            .cloned()
                            .unwrap_or(CType::Void);
                        let cname = safe_c_fn_name(fn_name);
                        (format!("{cname}({})", full_args.join(", ")), ret_ty)
                    }
                }
            }
            Expr::Field { object, name } => {
                let (obj_c, _) = self.emit_expr(object, vars);
                if name == "length" {
                    (format!("((double){obj_c}.len)"), CType::Num)
                } else {
                    (format!("{obj_c}.{name}"), CType::Num)
                }
            }
            Expr::Index { object, index } => {
                let (obj_c, obj_ty) = self.emit_expr(object, vars);
                let (idx_c, _) = self.emit_expr(index, vars);
                if obj_ty == CType::Dict {
                    (format!("setu_dict_get({obj_c}, {idx_c})"), CType::Num)
                } else {
                    (format!("{obj_c}.data[(int)({idx_c})]"), CType::Num)
                }
            }
        }
    }
}

fn param_to_c_type(pt: &ParamType) -> CType {
    match pt {
        ParamType::Any | ParamType::Num => CType::Num,
        ParamType::Text => CType::Text,
        ParamType::Bool => CType::Bool,
        ParamType::Unit(u) => CType::Unit(u.clone()),
        ParamType::Tensor(_) => CType::Tensor,
    }
}

fn value_type_to_c(vty: &ValueType) -> CType {
    match vty {
        ValueType::Unknown | ValueType::Num => CType::Num,
        ValueType::Unit(u) => CType::Unit(u.clone()),
        ValueType::Text => CType::Text,
        ValueType::Bool => CType::Bool,
        ValueType::Tensor(_) => CType::Tensor,
        ValueType::List => CType::List,
        ValueType::Dict => CType::Dict,
        ValueType::Void => CType::Void,
    }
}

fn safe_c_fn_name(name: &str) -> String {
    if name == "main" {
        "setu_fn_main".to_string()
    } else {
        safe_c_ident(name)
    }
}

fn safe_c_ident(name: &str) -> String {
    match name {
        "int" | "double" | "float" | "char" | "void" | "return" | "if" | "else" | "while"
        | "for" | "struct" | "const" | "static" | "bool" | "true" | "false" => {
            format!("setu_{name}")
        }
        _ => name.to_string(),
    }
}

fn escape_c_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::check;
    use crate::lexer::tokenize;
    use crate::parser::parse;

    #[test]
    fn generates_c_with_runtime_must_guard_and_tensor_dot() {
        let src = include_str!("../examples/hello.setu");
        let tokens = tokenize(src).unwrap();
        let prog = parse(&tokens).unwrap();
        let report = check(&prog).unwrap();
        let c_code = generate_c(&prog, &report);

        assert!(c_code.contains("/* [TARGET: ROBOT] [FAST REALTIME] */"));
        assert!(c_code.contains("SAFETY RULE VIOLATION in 'move_arm'"));
        assert!(c_code.contains("setu_tensor_dot(input, weights)"));
    }

    #[test]
    fn generates_test_runner_and_string_interpolation() {
        let src = "\
allow console
name = \"Setu\"
say \"Hello {name}!\"

test \"math works\":
    must 2 + 2 == 4
";
        let tokens = tokenize(src).unwrap();
        let prog = parse(&tokens).unwrap();
        let report = check(&prog).unwrap();

        let app_c = generate_c(&prog, &report);
        assert!(app_c.contains("setu_str_concat"));

        let test_c = generate_test_c(&prog, &report);
        assert!(test_c.contains("setu_test_0"));
        assert!(test_c.contains("PASS: math works"));
    }
}
