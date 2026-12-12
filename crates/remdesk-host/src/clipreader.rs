//! O leitor dos arquivos copiados no desktop, com a conta do dono.
//!
//! O ajudante (conta do sistema) não enxerga listas de arquivos na área de transferência. O
//! serviço abre por um instante `remdesk clip-reader` com a conta do dono, na área de trabalho
//! `winsta0\default`; ele escreve os caminhos na saída (um por linha) e fecha.

use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::windows::io::FromRawHandle;
use std::path::PathBuf;
use std::time::Duration;

use windows::core::PWSTR;
use windows::Win32::Foundation::{
    CloseHandle, SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT, WAIT_TIMEOUT,
};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CreateProcessAsUserW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
    TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject, CREATE_NO_WINDOW,
    EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW,
};

/// Quanto o serviço espera o leitor dos arquivos copiados.
const WAIT: Duration = Duration::from_secs(3);
/// A maior resposta aceita do leitor.
const MAX_OUT: u64 = 1024 * 1024;

/// `remdesk clip-reader`: escreve os caminhos copiados, um por linha, e sai. Sem registro: a
/// saída é só a lista.
pub fn reader_main() -> Result<(), String> {
    let list = crate::clipboard::read_files_checked()?;
    let mut out = std::io::stdout().lock();
    for p in list.unwrap_or_default() {
        writeln!(out, "{}", p.to_string_lossy()).map_err(|e| e.to_string())?;
    }
    out.flush().map_err(|e| e.to_string())
}

/// A saída do leitor em caminhos.
pub fn parse_output(out: &[u8]) -> Vec<PathBuf> {
    String::from_utf8_lossy(out)
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Roda o leitor com o token do dono (`winsta0\default`) e devolve a lista; `None` sem lista.
pub fn read_as_user(token: HANDLE) -> Result<Option<Vec<PathBuf>>, String> {
    let out = run_as_user(token, &["clip-reader"], WAIT)?;
    let v = parse_output(&out);
    Ok((!v.is_empty()).then_some(v))
}

/// Roda `remdesk <args>` com o token do dono, na área de trabalho `winsta0\default`, e devolve
/// o que ele escreveu na saída. Passado `wait`, ele é encerrado e vira erro.
pub fn run_as_user(token: HANDLE, args: &[&str], wait: Duration) -> Result<Vec<u8>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut line: Vec<u16> = format!("\"{}\" {}", exe.display(), args.join(" "))
        .encode_utf16()
        .chain([0])
        .collect();
    let mut desk: Vec<u16> = "winsta0\\default".encode_utf16().chain([0]).collect();
    // SAFETY: os identificadores e textos vivem durante as chamadas; cada um é fechado uma vez.
    unsafe {
        let (mut rd, mut wr) = (HANDLE::default(), HANDLE::default());
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: true.into(),
        };
        CreatePipe(&mut rd, &mut wr, Some(&sa), 0).map_err(|e| e.to_string())?;
        // só a ponta de escrita vai para o leitor
        let _ = SetHandleInformation(rd, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
        let mut size = 0usize;
        let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
        let mut buf = vec![0u8; size];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(buf.as_mut_ptr() as *mut c_void);
        let r = InitializeProcThreadAttributeList(Some(list), 1, None, &mut size).and_then(|_| {
            // e nenhum outro identificador herdável do serviço
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(&wr as *const HANDLE as *const c_void),
                std::mem::size_of::<HANDLE>(),
                None,
                None,
            )
        });
        if let Err(e) = r {
            let _ = CloseHandle(rd);
            let _ = CloseHandle(wr);
            return Err(e.to_string());
        }
        let si = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: std::mem::size_of::<STARTUPINFOEXW>() as u32,
                lpDesktop: PWSTR(desk.as_mut_ptr()),
                dwFlags: STARTF_USESTDHANDLES,
                hStdOutput: wr,
                ..Default::default()
            },
            lpAttributeList: list,
        };
        let mut pi = PROCESS_INFORMATION::default();
        let r = CreateProcessAsUserW(
            Some(token),
            None,
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
            None,
            None,
            &si.StartupInfo,
            &mut pi,
        );
        DeleteProcThreadAttributeList(list);
        // a nossa cópia da ponta de escrita sai: a leitura acaba quando o leitor fechar a dele
        let _ = CloseHandle(wr);
        if let Err(e) = r {
            let _ = CloseHandle(rd);
            return Err(format!("não consegui abrir o processo {}: {e}", args[0]));
        }
        let _ = CloseHandle(pi.hThread);
        let pipe = std::fs::File::from_raw_handle(rd.0 as _);
        let reading = std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ = pipe.take(MAX_OUT + 1).read_to_end(&mut out);
            out
        });
        let timed_out = WaitForSingleObject(pi.hProcess, wait.as_millis() as u32) == WAIT_TIMEOUT;
        if timed_out {
            let _ = TerminateProcess(pi.hProcess, 1);
        }
        let _ = CloseHandle(pi.hProcess);
        let out = reading.join().unwrap_or_default();
        if timed_out {
            return Err(format!("o processo {} não respondeu a tempo", args[0]));
        }
        if out.len() as u64 > MAX_OUT {
            return Err(format!("resposta grande demais do processo {}", args[0]));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saida_do_leitor_vira_caminhos() {
        let out = "C:\\a ção.csv\r\nD:\\pasta\n\n".as_bytes();
        assert_eq!(
            parse_output(out),
            vec![PathBuf::from("C:\\a ção.csv"), PathBuf::from("D:\\pasta")]
        );
        assert!(parse_output(b"").is_empty());
    }
}
