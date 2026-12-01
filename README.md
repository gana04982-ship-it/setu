# Setu (`setu`) — A Compiled, Safety-First Language for AI & Robotics

**Setu** ("Bridge") is an English-simple, statically verified programming language and compiler built from scratch in **Rust** (zero external dependencies) that compiles down to native machine code via **C99 + GCC**.

It was designed to eliminate the **Two-Language Problem** (Python readability vs. C/Rust speed) while introducing compiler-enforced **AI alignment laws**, **physics unit safety**, **compile-time tensor shape verification**, and **capability-based sandboxing**.

---

## Why Setu? (Problems Solved)

| Feature | Real-World Problem Solved |
| :--- | :--- |
| **Extreme-Simple Syntax** | Clean indented English (`say`, `give`, `to`, `repeat N times:`) with no `;` or `{ }`. |
| **Native Speed (Zero VM)** | Compiles `.setu` → C99 → native executable (`gcc -O2`) with zero interpreter overhead. |
| **Compile-Time Tensor Shapes** | Catches matrix dimension mismatches (`[6, 3] dot [3, 1]`) before code ever runs. |
| **Physics Unit Safety** | Blocks unit bugs (`10 meters + 5 seconds`) at compile time. |
| **AI Safety Laws (`rule` / `must` / `no`)** | Enforces unbreakable constraints (e.g. `must lr <= 0.2`, `no net`) both statically and via injected runtime guards. |
| **Capability Permissions (`allow`)** | Blocks unauthorized `console`, `files`, `motors`, or `net` access. |
| **Real-Time Mode (`fast`)** | Forbids unbounded `while` loops and runtime `goal` blocks inside real-time control functions. |
| **Hardware Placement (`on gpu`, `on robot`, `on cloud`)** | Preserves execution target metadata in the AST and generated code. |

---

## Compiler Architecture

```text
  .setu source code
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

**Observed Output (`setu run examples/setuml_studio.setu`):**
```text
Epoch 1 -> MSE Loss: 0.2885
Epoch 50 -> MSE Loss: 0.004416
Epoch 150 -> MSE Loss: 0.0012
Epoch 250 -> MSE Loss: 0.0004916
Training Complete! Learned Model Weights:
  w_study  = 0.5089
  w_attend = 0.3552
  w_bias   = 0.1654
Test Prediction (7.5h study, 85% attend): 84.89%
Generated interactive web app -> setuml_dashboard.html
```

---

## Quick Start

**Requirements:** Rust (`cargo`) and `gcc`.

```bash
# 1. Run all 18 compiler unit & safety tests
cargo test

# 2. Build the standalone compiler binary
cargo build --release

# 3. Compile and run SetuML Studio natively
cargo run --release -- run examples/setuml_studio.setu
```

### CLI Commands
```text
setu run <file.setu>    Check safety/shapes, compile to native binary, and run
setu build <file.setu>  Compile to a native executable
setu check <file.setu>  Run Setu Brain verification (units, shapes, rules, permissions)
setu c <file.setu>      Inspect generated C99 source code
setu parse <file.setu>  Inspect parsed AST
setu lex <file.setu>    Inspect lexer tokens
```

---

## Examples
- [`examples/setuml_studio.setu`](examples/setuml_studio.setu) — Local ML gradient-descent trainer + interactive web dashboard generator.
- [`examples/drone_autopilot.setu`](examples/drone_autopilot.setu) — Autonomous delivery drone simulation with GPU perception, cloud planning, and real-time flight safety laws.
- [`examples/robot_ai.setu`](examples/robot_ai.setu) — Matrix inference + motor safety demo.
- [`examples/hello.setu`](examples/hello.setu) — Minimal Setu syntax showcase.

## License
MIT — see [`LICENSE`](LICENSE).
