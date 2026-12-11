//! O que o Windows faz com pacotes endereçados a outra placa (`WeakHostReceive`).
//!
//! Com ele desligado, um pacote que chega pela rede de casa endereçado ao IP do Tailscale é
//! descartado (G4). Só lê, pela API do Windows (o texto dos comandos sai em português).

use windows::Win32::Foundation::NO_ERROR;
use windows::Win32::NetworkManagement::IpHelper::{
    ConvertInterfaceIndexToLuid, ConvertInterfaceLuidToAlias, FreeMibTable, GetIpInterfaceTable,
    MIB_IPINTERFACE_TABLE,
};
use windows::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows::Win32::Networking::WinSock::AF_INET;

fn alias(index: u32) -> String {
    let mut luid = NET_LUID_LH::default();
    let mut buf = [0u16; 257];
    // SAFETY: ponteiros válidos para variáveis locais; o tamanho do buffer vai junto.
    let ok = unsafe {
        ConvertInterfaceIndexToLuid(index, &mut luid) == NO_ERROR
            && ConvertInterfaceLuidToAlias(&luid, &mut buf) == NO_ERROR
    };
    if !ok {
        return format!("interface {index}");
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Os nomes das interfaces IPv4 que aceitam pacotes endereçados a outra placa.
pub fn weak_host_interfaces() -> Result<Vec<String>, String> {
    let mut table: *mut MIB_IPINTERFACE_TABLE = std::ptr::null_mut();
    // SAFETY: o Windows aloca a tabela; ela é lida dentro dos limites e liberada com FreeMibTable.
    unsafe {
        let r = GetIpInterfaceTable(AF_INET, &mut table);
        if r != NO_ERROR || table.is_null() {
            return Err(format!("GetIpInterfaceTable devolveu {}", r.0));
        }
        let t = &*table;
        let rows = std::slice::from_raw_parts(t.Table.as_ptr(), t.NumEntries as usize);
        let found = rows
            .iter()
            .filter(|r| r.WeakHostReceive != 0)
            .map(|r| r.InterfaceIndex)
            .collect::<Vec<_>>();
        FreeMibTable(table as *const _);
        Ok(found.into_iter().map(alias).collect())
    }
}
