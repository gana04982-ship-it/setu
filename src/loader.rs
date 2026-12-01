use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::ast::{Item, Program};
use crate::lexer;
use crate::parser;

/// Loads a `.setu` entry file and recursively resolves any `use` imports.
pub fn load_program(entry_path: &Path) -> Result<Program, String> {
    let mut visited = HashSet::new();
    load_recursive(entry_path, &mut visited, true)
}

fn load_recursive(
    file_path: &Path,
    visited: &mut HashSet<PathBuf>,
    is_entry: bool,
) -> Result<Program, String> {
    let canonical = fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    if !visited.insert(canonical.clone()) {
        return Ok(Program { items: Vec::new() });
    }

    let source = fs::read_to_string(file_path)
        .map_err(|err| format!("Could not read '{}': {err}", file_path.display()))?;

    let tokens = lexer::tokenize(&source).map_err(|err| format!("{err}"))?;
    let program = parser::parse(&tokens).map_err(|err| format!("{err}"))?;

    let base_dir = file_path.parent().unwrap_or_else(|| Path::new("."));
    let mut merged = Vec::new();

    for item in program.items {
        match item {
            Item::Use { path, line } => {
                let import_path = base_dir.join(&path);
                if !import_path.exists() {
                    return Err(format!(
                        "Import Error on line {line} in '{}':\n  Could not find module '{}'.\n  Fix: Check the file path or create '{}'.",
                        file_path.display(),
                        import_path.display(),
                        path
                    ));
                }
                let imported = load_recursive(&import_path, visited, false)?;
                for imp_item in imported.items {
                    match imp_item {
                        Item::Allow { .. } | Item::Rule(_) | Item::Function(_) => {
                            merged.push(imp_item);
                        }
                        // Only run top-level statements and tests from the main entry file
                        Item::Stmt(_) | Item::Test(_) | Item::Use { .. } => {}
                    }
                }
            }
            Item::Test(_) | Item::Stmt(_) if !is_entry => {}
            other => merged.push(other),
        }
    }

    Ok(Program { items: merged })
}
