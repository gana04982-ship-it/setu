# Setu Language for VS Code

Syntax highlighting, auto-indentation, and code snippets (`rule`, `to`, `test`) for **Setu** (`.setu`) files.

## Local Install
From the root of the Setu repository:
```powershell
# Windows
Copy-Item -Recurse -Force editors\vscode-setu "$env:USERPROFILE\.vscode\extensions\setu-language-0.1.0"
```
```bash
# Linux / macOS
cp -r editors/vscode-setu ~/.vscode/extensions/setu-language-0.1.0
```
Then reload VS Code (`Ctrl+Shift+P` → `Developer: Reload Window`).
