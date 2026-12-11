//! Ler a senha do console sem mostrar o que é digitado.

use std::io::BufRead;

use windows::Win32::System::Console::{
    GetConsoleMode, GetStdHandle, SetConsoleMode, CONSOLE_MODE, ENABLE_ECHO_INPUT, STD_INPUT_HANDLE,
};

fn read_line(input: &mut impl BufRead) -> Result<String, String> {
    let mut s = String::new();
    let n = input
        .read_line(&mut s)
        .map_err(|e| format!("não consegui ler a senha: {e}"))?;
    if n == 0 {
        return Err("a entrada acabou antes da senha".into());
    }
    Ok(s.trim_end_matches(['\r', '\n']).to_string())
}

/// Pede a senha duas vezes. Num console, sem eco; numa entrada redirecionada, lê duas linhas.
pub fn read_password_twice() -> Result<String, String> {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    // SAFETY: só lê e muda o modo do console da própria entrada, e devolve o modo antigo.
    let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) }.ok();
    let mut mode = CONSOLE_MODE::default();
    let console = handle.is_some_and(|h| unsafe { GetConsoleMode(h, &mut mode) }.is_ok());
    if console {
        let h = handle.unwrap_or_default();
        let _ = unsafe { SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT) };
        eprint!("Nova senha do RemDesk (mínimo de 10 letras): ");
        let a = read_line(&mut input);
        eprint!("\nDe novo: ");
        let b = read_line(&mut input);
        eprintln!();
        let _ = unsafe { SetConsoleMode(h, mode) };
        let (a, b) = (a?, b?);
        if a != b {
            return Err("as duas senhas não são iguais".into());
        }
        return Ok(a);
    }
    let (a, b) = (read_line(&mut input)?, read_line(&mut input)?);
    if a != b {
        return Err("as duas senhas não são iguais".into());
    }
    Ok(a)
}
