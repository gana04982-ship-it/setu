mod ast;
mod checker;
mod codegen;
mod lexer;
mod parser;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.len() < 3 {
        print_usage();
        process::exit(1);
    }

    let command = args[1].as_str();
    let path = &args[2];

    let source = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("Could not read '{path}': {err}");
            process::exit(1);
        }
    };

    let tokens = match lexer::tokenize(&source) {
        Ok(t) => t,
        Err(err) => {
            eprintln!("{err}");
            process::exit(1);
        }
    };

    if command == "lex" {
        println!("Lexed {} tokens from '{}':\n", tokens.len(), path);
        for tok in tokens {
            println!("{:>3}:{:<3}  {:?}", tok.line, tok.col, tok.kind);
        }
        return;
    }

    let program = match parser::parse(&tokens) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("{err}");
            process::exit(1);
        }
    };

    if command == "parse" {
        println!("Parsed {} top-level items from '{}':\n", program.items.len(), path);
        println!("{program:#?}");
        return;
    }

    let report = match checker::check(&program) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("{err}");
            process::exit(1);
        }
    };

    match command {
        "check" => {
            println!("Setu Brain Check Passed for '{path}'!");
            println!(
                "  Allowed permissions : {}",
                if report.allowed_capabilities.is_empty() {
                    "(none)".to_string()
                } else {
                    report.allowed_capabilities.join(", ")
                }
            );
            println!("  Safety rules verified: {}", report.rules_checked);
            println!("  Functions verified   : {}", report.functions_checked);
            for (name, ret) in &report.function_return_types {
                println!("    - {name}() -> {ret}");
            }
        }
        "c" => {
            let c_code = codegen::generate_c(&program, &report);
            println!("{c_code}");
        }
        "build" => {
            let c_code = codegen::generate_c(&program, &report);
            let exe_path = compile_with_gcc(path, &c_code);
            println!("Built native executable: {}", exe_path.display());
        }
        "run" => {
            let c_code = codegen::generate_c(&program, &report);
            let exe_path = compile_with_gcc(path, &c_code);
            let status = Command::new(&exe_path).status().unwrap_or_else(|e| {
                eprintln!("Could not run '{}': {e}", exe_path.display());
                process::exit(1);
            });
            if !status.success() {
                process::exit(status.code().unwrap_or(1));
            }
        }
        _ => {
            print_usage();
            process::exit(1);
        }
    }
}

fn compile_with_gcc(source_path: &str, c_code: &str) -> PathBuf {
    let build_dir = PathBuf::from("target").join("setu_build");
    if let Err(err) = fs::create_dir_all(&build_dir) {
        eprintln!("Could not create build folder '{}': {err}", build_dir.display());
        process::exit(1);
    }

    let stem = Path::new(source_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("program");

    let c_path = build_dir.join(format!("{stem}.c"));
    let exe_name = if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_string()
    };
    let exe_path = build_dir.join(exe_name);

    if let Err(err) = fs::write(&c_path, c_code) {
        eprintln!("Could not write generated C file '{}': {err}", c_path.display());
        process::exit(1);
    }

    let output = Command::new("gcc")
        .arg("-O2")
        .arg(&c_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .unwrap_or_else(|e| {
            eprintln!("Failed to run 'gcc': {e}");
            eprintln!("Fix: Make sure GCC is installed and on your PATH.");
            process::exit(1);
        });

    if !output.status.success() {
        eprintln!("GCC failed to compile generated C code:");
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        process::exit(1);
    }

    exe_path
}

fn print_usage() {
    eprintln!("Setu Compiler v0.1 (Step 5: Native C/GCC Compiler)");
    eprintln!("Usage:");
    eprintln!("  cargo run -- run <file.setu>    Check, compile to machine code, and run");
    eprintln!("  cargo run -- build <file.setu>  Compile to a native .exe binary");
    eprintln!("  cargo run -- check <file.setu>  Run Setu Brain safety & shape checks");
    eprintln!("  cargo run -- c <file.setu>      Print generated C code");
    eprintln!("  cargo run -- parse <file.setu>  Print parsed AST");
    eprintln!("  cargo run -- lex <file.setu>    Print tokens");
}
