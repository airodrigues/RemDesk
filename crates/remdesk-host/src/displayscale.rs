//! A escala do Windows de cada monitor (design de 2026-12-12).
//!
//! O Windows não tem um jeito documentado de um programa mudar a escala. Usamos os pedidos
//! −3 (ler) e −4 (gravar) de `DisplayConfigGetDeviceInfo` / `DisplayConfigSetDeviceInfo`,
//! não documentados; as estruturas abaixo foram escritas a partir da descrição delas. A
//! escala é um ajuste **da conta** que está na tela: no serviço, isto roda num processo curto
//! (`remdesk display-scale`) aberto com a conta do dono.

use remdesk_host_core::scale::{plan_apply, plan_restore, MonScale, SetRel};
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo, GetDisplayConfigBufferSizes,
    QueryDisplayConfig, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
    DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, LUID};

/// Pedido −3: a escala atual, relativa à recomendada, e a faixa aceita.
#[repr(C)]
struct GetScale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    min_rel: i32,
    cur_rel: i32,
    max_rel: i32,
}

/// Pedido −4: grava a escala relativa à recomendada.
#[repr(C)]
struct SetScale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    rel: i32,
}

fn header<T>(kind: i32, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(kind),
        size: std::mem::size_of::<T>() as u32,
        adapterId: adapter,
        id,
    }
}

fn wide(s: &[u16]) -> String {
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..n])
}

/// Um monitor ativo e onde pedir a escala dele (a origem).
struct Active {
    mon: MonScale,
    adapter: LUID,
    source: u32,
}

fn active() -> Result<Vec<Active>, String> {
    // SAFETY: os vetores têm o tamanho que o Windows pediu; cada pedido leva o próprio tamanho.
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        let r = GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm);
        if r != ERROR_SUCCESS {
            return Err(format!("GetDisplayConfigBufferSizes: {}", r.0));
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        let r = QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            None,
        );
        if r != ERROR_SUCCESS {
            return Err(format!("QueryDisplayConfig: {}", r.0));
        }
        paths.truncate(np as usize);
        modes.truncate(nm as usize);
        let mut out = Vec::new();
        for p in &paths {
            let (sa, si) = (p.sourceInfo.adapterId, p.sourceInfo.id);
            let mut g = GetScale {
                header: header::<GetScale>(-3, sa, si),
                min_rel: 0,
                cur_rel: 0,
                max_rel: 0,
            };
            if DisplayConfigGetDeviceInfo(&mut g.header) != 0 {
                continue; // monitor que não informa escala: fica de fora
            }
            let mut t = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(
                    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME.0,
                    p.targetInfo.adapterId,
                    p.targetInfo.id,
                ),
                ..Default::default()
            };
            let mut s = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: header::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(
                    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME.0,
                    sa,
                    si,
                ),
                ..Default::default()
            };
            let _ = DisplayConfigGetDeviceInfo(&mut s.header);
            if DisplayConfigGetDeviceInfo(&mut t.header) != 0 {
                continue;
            }
            // a largura vem do modo da origem (pixels físicos)
            let width = modes
                .get(p.sourceInfo.Anonymous.modeInfoIdx as usize)
                .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
                .map_or(0, |m| m.Anonymous.sourceMode.width);
            let id = wide(&t.monitorDevicePath);
            if id.is_empty() || out.iter().any(|a: &Active| a.mon.id == id) {
                continue; // espelhado: a mesma tela em dois caminhos
            }
            out.push(Active {
                mon: MonScale {
                    id,
                    name: wide(&s.viewGdiDeviceName),
                    min_rel: g.min_rel,
                    cur_rel: g.cur_rel,
                    max_rel: g.max_rel,
                    width,
                },
                adapter: sa,
                source: si,
            });
        }
        Ok(out)
    }
}

/// Os monitores ativos e a escala de cada um.
pub fn list() -> Result<Vec<MonScale>, String> {
    Ok(active()?.into_iter().map(|a| a.mon).collect())
}

/// Grava cada troca no monitor de mesmo `id`; monitor que não está mais ativo é pulado.
pub fn set(changes: &[SetRel]) -> Result<(), String> {
    let act = active()?;
    for c in changes {
        let Some(a) = act.iter().find(|a| a.mon.id == c.id) else {
            continue;
        };
        let p = SetScale {
            header: header::<SetScale>(-4, a.adapter, a.source),
            rel: c.rel,
        };
        // SAFETY: a estrutura começa pelo cabeçalho e leva o próprio tamanho.
        let r = unsafe { DisplayConfigSetDeviceInfo(&p.header) };
        if r != 0 {
            return Err(format!(
                "o Windows recusou a escala de {} (código {r})",
                a.mon.name
            ));
        }
    }
    Ok(())
}

/// As trocas num argumento só: o JSON em hexadecimal (sem aspas nem espaços na linha de
/// comando).
pub fn encode_arg(changes: &[SetRel]) -> String {
    serde_json::to_vec(changes)
        .unwrap_or_default()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn decode_arg(s: &str) -> Result<Vec<SetRel>, String> {
    if !s.len().is_multiple_of(2) {
        return Err("argumento inválido".into());
    }
    let bytes = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2).unwrap_or("zz"), 16))
        .collect::<Result<Vec<u8>, _>>()
        .map_err(|_| "argumento inválido".to_string())?;
    serde_json::from_slice(&bytes).map_err(|_| "argumento inválido".to_string())
}

/// `remdesk display-scale list` (JSON dos monitores) e `remdesk display-scale set <hex>`
/// (`{"ok":true}` ou `{"ok":false,"error":"…"}`). Sem registro: a saída é só o JSON.
pub fn command_main(args: &[String]) -> Result<(), String> {
    let out = match (args.first().map(String::as_str), args.get(1)) {
        (Some("list"), None) => serde_json::to_string(&list()?).map_err(|e| e.to_string())?,
        (Some("set"), Some(hex)) => {
            let r = decode_arg(hex).and_then(|c| set(&c));
            match r {
                Ok(()) => serde_json::json!({ "ok": true }).to_string(),
                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            }
        }
        _ => return Err("uso: remdesk display-scale list | set <trocas>".into()),
    };
    println!("{out}");
    Ok(())
}

/// Volta ao antes ao sair de escopo, mesmo com erro no meio.
struct Back(Option<remdesk_host_core::scale::Before>);

impl Drop for Back {
    fn drop(&mut self) {
        if let Some(b) = self.0.take() {
            let r = list().and_then(|m| set(&plan_restore(&m, &b)));
            println!("voltando: {r:?}");
        }
    }
}

fn show(when: &str) {
    match list() {
        Ok(l) => {
            for m in l {
                let pct = remdesk_host_core::scale::pct_of(&m, m.cur_rel);
                println!("{when}: {} {pct}% (relativo {})", m.name, m.cur_rel);
            }
        }
        Err(e) => println!("{when}: {e}"),
    }
}

/// `remdesk diag-scale [--seconds S]`: põe os monitores em 150%, espera e volta.
pub fn diag(seconds: u64) -> Result<(), String> {
    show("antes");
    let mons = list()?;
    let ask = remdesk_host_core::scale::Ask { pct: 150, min_w: 0 };
    let (before, sets) = plan_apply(&mons, None, "diag", ask);
    let _back = Back(before);
    set(&sets)?;
    std::thread::sleep(std::time::Duration::from_millis(1500));
    show("durante");
    std::thread::sleep(std::time::Duration::from_secs(seconds.saturating_sub(1)));
    drop(_back);
    std::thread::sleep(std::time::Duration::from_millis(1500));
    show("depois");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argumento_vai_e_volta() {
        let v = vec![SetRel {
            id: r"\\?\DISPLAY#WAM2700#5&1&UID#{e6f07b5f}".into(),
            rel: -4,
        }];
        assert_eq!(decode_arg(&encode_arg(&v)).unwrap(), v);
        assert!(decode_arg("zz").is_err());
        assert!(decode_arg("abc").is_err());
    }

    #[test]
    fn listar_neste_desktop_devolve_os_monitores() {
        // só lê
        let l = list().unwrap();
        assert!(!l.is_empty());
        assert!(l.iter().all(|m| !m.id.is_empty()
            && m.name.starts_with(r"\\.\")
            && m.min_rel <= m.max_rel
            && m.width > 0));
    }
}
