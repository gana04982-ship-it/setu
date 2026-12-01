# Setu Language Design & Roadmap

**Setu** ("Bridge") is an **extreme-simple**, English-readable, compiled programming language built for the AI, ML, Robotics, and AGI era.

## Extreme Simple Syntax
- Variables: `speed = 2 mps`
- Output: `say "Hello"`
- Functions: `to move_arm(target meters, speed mps) fast:`
- Return: `give output`
- Placement: `on robot`, `on gpu`, `on cloud`, `on edge`
- Safety laws: `rule safe_robot:` with `must ...` and `no net`
- Tensor shapes: `weights [128, 64]`, matrix math `input dot weights`
- AI synthesis: `goal "Sort tasks fast"`

## Core Architecture
```
Setu Code (.setu) -> [Lexer] -> [Parser / AST] -> [Safety, Unit, Shape & Rule Checker] -> [Graph IR] -> [Native C / GCC / GPU / Wasm]
```

## Build Steps
1. **Step 1 (Done):** Blueprint & 13 Superpowers Specification
2. **Step 2 (Done):** Extreme-Simple Lexer (indentation, units, tensors, `on` placement, `rule`/`must`/`goal` tokens)
3. **Step 3 (Done):** Parser (Building the Abstract Syntax Tree)
4. **Step 4 (Done):** The Setu Brain (Types, Tensor Shapes, Physical Units, Capabilities & `rule`/`must` Enforcement)
5. **Step 5 (Done):** Native C Backend & GCC Compilation (Compiling `.setu` to real `0`s and `1`s `.exe` binaries)
6. **Step 6 (Done):** Standalone `setu.exe` CLI, Documentation & Autonomous Drone Showcase Project
