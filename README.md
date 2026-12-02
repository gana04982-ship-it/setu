# Setu (`setu`) — A Compiled, Safety-First Language for AI & Robotics

[![Setu Compiler CI](https://github.com/gana04982-ship-it/setu/actions/workflows/ci.yml/badge.svg)](https://github.com/gana04982-ship-it/setu/actions/workflows/ci.yml)
![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)

**Website:** https://gana04982-ship-it.github.io/setu/  
**Creator:** [gana04982-ship-it](https://github.com/gana04982-ship-it)

**Setu** ("Bridge") is an English-simple, statically verified programming language and compiler built from scratch in **Rust** (zero external crate dependencies) that compiles down to native machine code via **C99 + GCC**.

It solves the **Two-Language Problem** (Python readability vs. C/Rust speed) while introducing compiler-enforced **AI safety laws**, **physics unit checking**, **compile-time tensor shape verification**, **capability sandboxing**, **built-in unit testing**, and **multi-file imports**.

---

## Why Setu? (Problems Solved)

| Feature | Real-World Problem Solved |
| :--- | :--- |
| **Extreme-Simple Syntax** | Indented English (`say`, `give`, `to`, `repeat N times:`, `"Hi {name}"`) with zero `;` or `{ }`. |
| **Native Speed (Zero VM)** | Compiles `.setu` → C99 → native binary (`gcc -O2`) with zero interpreter overhead. |
| **Compile-Time Tensor Shapes** | Catches matrix dimension mismatches (`[6, 3] dot [3, 1]`) before code ever runs. |
| **Physics Unit Safety** | Blocks unit bugs (`10 meters + 5 seconds`) at compile time. |
| **AI Safety Laws (`rule` / `must` / `no`)** | Enforces constraints (e.g. `must lr <= 0.2`, `no net`) both statically and via injected runtime guards. |
| **Capability Sandboxing (`allow`)** | Blocks unauthorized `console`, `files`, `motors`, or `net` access. |
| **Real-Time Mode (`fast`)** | Forbids unbounded `while` loops and runtime `goal` blocks inside real-time functions. |
| **Multi-File + Built-In `test`** | Split code with `use helpers` and run native tests with `setu test`. |
| **Pythonic Ergonomics** | `range()`, list comprehensions (`[x * x for x in nums if x > 2]`), dicts (`{"a": 1}`), default params, `len`/`sum`/`abs`/`min`/`max`, `.append()`, `.upper()`. |
| **IDE Ready** | Includes a VS Code / Cursor extension in [`editors/vscode-setu/`](editors/vscode-setu/). |

---

## Compiler Architecture

```text
  .setu project (main.setu + `use` imports)
         │
         ▼  src/lexer.rs     (Tokenizer + Indentation Stack + Unit Lookahead)
    Token Stream
         │
         ▼  src/parser.rs    (Recursive Descent + Precedence Climbing -> AST)
   Abstract Syntax Tree (src/ast.rs)
         │
         ▼  src/checker.rs   (Type, Unit, Tensor Shape, Capability & Rule Verifier)
   Verified Program + CheckReport
         │
         ▼  src/codegen.rs   (C99 Transpiler + SetuTensor Runtime + Guard Injection)
    Native Binary via gcc -O2
```

---

## Real Software Demo: SetuML Studio

[`examples/setuml_studio.setu`](examples/setuml_studio.setu) is a complete local Machine Learning trainer written in Setu:
- Enforces `rule safe_training:` (`must lr <= 0.2`, `no net`) so data never leaves the machine.
- Trains a linear model over **250 epochs** using real matrix gradient descent (`dot`, `transpose`, `tensor_mean`).
- Exports a standalone interactive HTML5/Canvas dashboard (`setuml_dashboard.html`) with the trained weights and loss curve.
- Includes a native `test "train_step reduces MSE loss safely":` block verified by `setu test`.

```text
allow console, files

rule safe_training:
    must lr <= 0.2
    no net

on gpu
to train_step(X [6, 3], y [6, 1], weights [3, 1], lr num) under safe_training:
    preds = X dot weights
    errors = preds - y
    grad = transpose(X) dot errors
    step = grad * (lr / 6)
    give weights - step
```

---

## Quick Start & Installation

**Requirements:** Rust (`cargo`) and `gcc`.

### Install `setu` Globally
```powershell
# Windows PowerShell
.\install.ps1
```
```bash
# Linux / macOS
./install.sh
```

### Create & Run Your First Setu Project
```bash
setu new my_ai_app
cd my_ai_app
setu test
setu run
```

### Install VS Code Extension (`setu-language`)
```powershell
code --install-extension editors\vscode-setu\setu-language-0.1.0.vsix
```

### All CLI Commands
```text
setu new <project>        Scaffold a multi-file Setu project with tests
setu run [file.setu]      Check safety/shapes, compile to native binary, and run
setu test [file.setu]     Run built-in 'test' blocks natively
setu build [file.setu]    Compile to a native executable
setu check [file.setu]    Run Setu Brain verification (units, shapes, rules, permissions)
setu c [file.setu]        Inspect generated C99 source code
setu parse <file.setu>    Inspect parsed AST
setu lex <file.setu>      Inspect lexer tokens
```

---

## Project Layout
- [`src/`](src/) — Compiler source (`lexer.rs`, `ast.rs`, `parser.rs`, `loader.rs`, `checker.rs`, `codegen.rs`, `main.rs`).
- [`examples/`](examples/) — [`setuml_studio.setu`](examples/setuml_studio.setu), [`python_powers.setu`](examples/python_powers.setu), [`drone_autopilot.setu`](examples/drone_autopilot.setu), [`robot_ai.setu`](examples/robot_ai.setu), [`hello.setu`](examples/hello.setu).
- [`editors/vscode-setu/`](editors/vscode-setu/) — VS Code syntax highlighting, indentation rules & snippets.
- [`docs/index.html`](docs/index.html) — Landing page for GitHub Pages.
- [`.github/workflows/`](.github/workflows/) — Cross-platform CI (`ci.yml`) & multi-OS release binaries (`release.yml`).

## License
MIT — see [`LICENSE`](LICENSE).
