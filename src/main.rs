mod ast;
mod checker;
mod codegen;
mod lexer;
mod loader;
mod parser;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.len() < 2 {
        print_usage();
        process::exit(1);
    }

    let command = args[1].as_str();
    match command {
        "version" | "--version" | "-v" => {
            println!("setu {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        "help" | "--help" | "-h" => {
            print_usage();
            return;
        }
        "new" => {
            let name = args.get(2).map(String::as_str).unwrap_or_else(|| {
                eprintln!("Usage: setu new <project_name>");
                process::exit(1);
            });
            scaffold_project(name);
            return;
        }
        _ => {}
    }

    let path = args.get(2).map(String::as_str).unwrap_or("main.setu");

    if command == "lex" || command == "parse" {
        let source = fs::read_to_string(path).unwrap_or_else(|err| {
            eprintln!("Could not read '{path}': {err}");
            process::exit(1);
        });
        let tokens = lexer::tokenize(&source).unwrap_or_else(|err| {
            eprintln!("{err}");
            process::exit(1);
        });
        if command == "lex" {
            println!("Lexed {} tokens from '{}':\n", tokens.len(), path);
            for tok in tokens {
                println!("{:>3}:{:<3}  {:?}", tok.line, tok.col, tok.kind);
            }
            return;
        }
        let program = parser::parse(&tokens).unwrap_or_else(|err| {
            eprintln!("{err}");
            process::exit(1);
        });
        println!("Parsed {} top-level items from '{}':\n", program.items.len(), path);
        println!("{program:#?}");
        return;
    }

    let program = loader::load_program(Path::new(path)).unwrap_or_else(|err| {
        eprintln!("{err}");
        process::exit(1);
    });

    let report = checker::check(&program).unwrap_or_else(|err| {
        eprintln!("{err}");
        process::exit(1);
    });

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
            println!("  Tests verified       : {}", report.tests_checked);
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
            let exe_path = compile_with_gcc(path, &c_code, false);
            println!("Built native executable: {}", exe_path.display());
        }
        "run" => {
            let c_code = codegen::generate_c(&program, &report);
            let exe_path = compile_with_gcc(path, &c_code, true);
            run_binary(&exe_path);
        }
        "test" => {
            if report.tests_checked == 0 {
                println!("No 'test \"...\":' blocks found in '{path}'. (Brain check passed!)");
                return;
            }
            let c_code = codegen::generate_test_c(&program, &report);
            let exe_path = compile_with_gcc(&format!("{path}_tests"), &c_code, true);
            run_binary(&exe_path);
        }
        _ => {
            print_usage();
            process::exit(1);
        }
    }
}

fn run_binary(exe_path: &Path) {
    let status = Command::new(exe_path).status().unwrap_or_else(|e| {
        eprintln!("Could not run '{}': {e}", exe_path.display());
        process::exit(1);
    });
    if !status.success() {
        process::exit(status.code().unwrap_or(1));
    }
}

fn compile_with_gcc(source_path: &str, c_code: &str, temp_output: bool) -> PathBuf {
    let temp_dir = env::temp_dir().join("setu_build");
    if let Err(err) = fs::create_dir_all(&temp_dir) {
        eprintln!("Could not create temp build folder '{}': {err}", temp_dir.display());
        process::exit(1);
    }

    let stem = Path::new(source_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("program");

    let c_path = temp_dir.join(format!("{stem}.c"));
    let exe_name = if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_string()
    };
    let exe_path = if temp_output {
        temp_dir.join(exe_name)
    } else {
        PathBuf::from(exe_name)
    };

    if let Err(err) = fs::write(&c_path, c_code) {
        eprintln!("Could not write generated C file '{}': {err}", c_path.display());
        process::exit(1);
    }

    let output = Command::new("gcc")
        .arg("-O2")
        .arg(&c_path)
        .arg("-o")
        .arg(&exe_path)
        .arg("-lm")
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

fn scaffold_project(name: &str) {
    let root = Path::new(name);
    if root.exists() {
        eprintln!("Folder '{name}' already exists.");
        process::exit(1);
    }
    if let Err(err) = fs::create_dir_all(root) {
        eprintln!("Could not create '{name}': {err}");
        process::exit(1);
    }

    let helpers_setu = "\
rule safe_limit:
    must x >= 0

to double_safe(x num) under safe_limit, pure:
    give x * 2
";

    let main_setu = format!(
        "\
allow console
use helpers

app_name = \"{name}\"
say \"Welcome to {{app_name}}!\"

value = double_safe(21)
say \"21 doubled safely is {{value}}\"

test \"double_safe works\":
    must double_safe(5) == 10
    must double_safe(0) == 0
"
    );

    let gitignore = "*.exe\n";

    fs::write(root.join("helpers.setu"), helpers_setu).expect("write helpers.setu");
    fs::write(root.join("main.setu"), main_setu).expect("write main.setu");
    fs::write(root.join(".gitignore"), gitignore).expect("write .gitignore");

    println!("Created new Setu project '{name}/'!");
    println!("  cd {name}");
    println!("  setu test");
    println!("  setu run");
}

fn print_usage() {
    eprintln!("Setu Compiler v{} — AI, Robotics & Safety-First Language", env!("CARGO_PKG_VERSION"));
    eprintln!("Usage:");
    eprintln!("  setu new <project>        Create a new starter Setu project");
    eprintln!("  setu run [file.setu]      Check, compile to native binary, and run (default: main.setu)");
    eprintln!("  setu test [file.setu]     Run built-in 'test' blocks (default: main.setu)");
    eprintln!("  setu build [file.setu]    Compile to a native executable");
    eprintln!("  setu check [file.setu]    Run Setu Brain safety & shape checks");
    eprintln!("  setu c [file.setu]        Print generated C99 code");
    eprintln!("  setu parse <file.setu>    Print parsed AST");
    eprintln!("  setu lex <file.setu>      Print tokens");
    eprintln!("  setu --version            Show compiler version");
}
