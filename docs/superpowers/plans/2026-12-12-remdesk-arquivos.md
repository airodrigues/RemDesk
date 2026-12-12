# RemDesk: passar arquivos — plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. **Neste projeto a execução é nativa** (regra do dono): o próprio agente implementa, tarefa por tarefa, e uma revisão independente só no fim.

**Goal:** passar arquivos de até 100 MB entre o aparelho que controla (notebook, S25) e o desktop, nas duas direções, pela página do RemDesk.

**Architecture:** os bytes vão por duas rotas HTTP novas do servidor (`POST /api/files` para mandar, `GET /api/files/{autorização}` para baixar), fora da conexão de trabalho. O servidor lê e grava os arquivos por uma peça `UserFiles` que, no serviço, se passa pela conta do dono que está na tela. O ajudante só vê os arquivos copiados no Explorer (vigia da área de transferência, que já existe para texto) e põe na área de transferência os arquivos que chegaram. A página ganha o arrastar, o item do menu, a barra de progresso e a faixa "Baixar".

**Tech Stack:** Rust (`axum` 0.8, `tokio`, `windows` 0.101), JavaScript puro na página `assets/index.html`. Nenhuma biblioteca nova prevista.

**Spec:** `docs/superpowers/specs/2026-12-12-remdesk-arquivos-design.md` (aprovado em 2026-12-12). Ler junto com ele.

## Global Constraints

- Limite de **100 MB por arquivo** (`100 * 1024 * 1024` bytes), nas duas direções.
- Destino no desktop: `Downloads\RemDesk\` da conta do dono (a pasta Downloads de verdade dele, achada com o token dele). Nome provisório durante a gravação: `<nome>.remdesk-parte`.
- Nunca sobrescrever: nome repetido vira `nome (2).ext`, `nome (3).ext`…
- Toda leitura e gravação de arquivo com a conta do dono que está na tela; ninguém na conta, sessão bloqueada ou janela de permissão à vista: nada passa.
- Autorização de download: uso único, **60 s**, presa ao arquivo e à sessão.
- O registro anota direção, tamanho e resultado, **nunca o nome do arquivo nem o caminho**.
- Ao conectar, o que já estava copiado no desktop não é oferecido; nas telas de senha nada é lido.
- Pastas não passam. Textos da página fixados pelo spec: "Pastas não passam: compacte em .zip antes.", "<nome> tem <N> MB; o limite é 100 MB.", "Entre na conta do Windows para passar arquivos.", "Desbloqueie o desktop para passar arquivos.", "<nome> chegou em Downloads\RemDesk. Já está copiado: Ctrl+V cola no desktop.", "<nome> chegou em Downloads\RemDesk (o desktop está bloqueado: não ficou copiado).".
- Testes usam nomes e arquivos inventados; nada do dono entra no repositório. Logins e nomes de máquina dos testes: `dono@example.com`, `pc.example.ts.net`.
- Dependência nova: só se inevitável, conferida com `cargo tree` (nada GPL nem AGPL).
- Reinstalar o serviço é ponto de autorização do dono, pedido na hora.
- Commits em português, terminando em `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`; só os arquivos mudados, pelo caminho.
- Testes da fase 2: `cargo test -p remdesk-host -p remdesk-host-core` (não usar `--workspace`, que dispara o aviso do firewall).

## Review Focus

1. **Nome estranho vindo da página** (emoji, acento, 300 letras, `..\..\x`, `con.txt`, só pontos): vira um nome válido dentro de `Downloads\RemDesk`, com a extensão. Teste em Task 1.
2. **Corpo maior que o declarado ou acima de 100 MB** (página mentindo no `Content-Length`): a gravação para em 100 MB, o provisório é apagado, resposta 413. Teste em Task 4.
3. **O mesmo arquivo copiado de novo no desktop depois de fechar a faixa com "×":** a faixa volta (só o eco do que veio da página é bloqueado, não a repetição). Teste em Task 5.
4. **Arquivo apagado ou trocado no desktop entre a oferta e o "Baixar":** resposta de erro clara, nada de download vazio. Teste em Task 5.
5. **Envio interrompido** (aba fechada, conexão caiu, outro aparelho assumiu): nenhum `.remdesk-parte` sobra. Teste em Task 4.

---

### Task 1: Regras puras dos arquivos (`remdesk-host-core/src/files.rs`)

**Files:**
- Create: `crates/remdesk-host-core/src/files.rs`
- Modify: `crates/remdesk-host-core/src/lib.rs` (`pub mod files;`)

**Interfaces:**
- Produces:
  - `pub const MAX_FILE: u64 = 100 * 1024 * 1024;`
  - `pub const TICKET_TTL: Duration = Duration::from_secs(60);`
  - `pub fn sanitize_name(raw: &str) -> String`
  - `pub fn unique_name(name: &str, exists: impl Fn(&str) -> bool) -> String`
  - `pub struct Entry { pub path: PathBuf, pub name: String, pub size: u64, pub is_dir: bool }`
  - `pub struct OfferItem { pub id: u32, pub name: String, pub size: u64 }` (`Serialize`)
  - `pub struct TooBig { pub name: String, pub size: u64 }` (`Serialize`)
  - `pub struct Offer { pub files: Vec<OfferItem>, pub dirs: u32, pub too_big: Vec<TooBig> }`
  - `pub struct Offers` com `new()`, `fn offer(&mut self, entries: Vec<Entry>) -> Offer` (troca a oferta anterior inteira; ids crescem), `fn ticket(&mut self, id: u32, session: &str, now: Instant) -> Option<String>`, `fn redeem(&mut self, ticket: &str, now: Instant) -> Option<(PathBuf, String, u64, String)>` (caminho, nome, tamanho, código da sessão que pediu; o servidor só entrega se `SessionManager::accepts(código, aparelho que pede, agora)`), `fn clear(&mut self)`.

- [ ] **Step 1: Escrever os testes que falham**

```rust
#[test] fn nome_sem_caminho_nem_caracteres_proibidos() {
    assert_eq!(sanitize_name(r"..\..\pasta/a:b*c?.txt"), "a_b_c_.txt");
}
#[test] fn nome_reservado_ganha_sublinhado() {
    assert_eq!(sanitize_name("con.txt"), "_con.txt");
    assert_eq!(sanitize_name("COM1"), "_COM1");
}
#[test] fn pontos_e_espacos_no_fim_saem_e_vazio_vira_arquivo() {
    assert_eq!(sanitize_name("relatorio. . "), "relatorio");
    assert_eq!(sanitize_name(" ..."), "arquivo");
}
#[test] fn nome_comprido_mantem_a_extensao() {
    let n = sanitize_name(&format!("{}.xlsx", "á".repeat(300)));
    assert!(n.ends_with(".xlsx") && n.encode_utf16().count() <= 200);
}
#[test] fn acento_e_emoji_ficam() { assert_eq!(sanitize_name("ação 😀.csv"), "ação 😀.csv"); }
#[test] fn nome_repetido_ganha_numero() {
    let tem = |n: &str| n == "a.txt" || n == "a (2).txt";
    assert_eq!(unique_name("a.txt", tem), "a (3).txt");
    assert_eq!(unique_name("b", |_| false), "b");
}
#[test] fn oferta_separa_pastas_e_grandes() {
    let mut o = Offers::new();
    let r = o.offer(vec![entry("a.csv", 10, false), entry("p", 0, true), entry("g.zip", MAX_FILE + 1, false)]);
    assert_eq!(r.files.len(), 1); assert_eq!(r.dirs, 1); assert_eq!(r.too_big[0].name, "g.zip");
}
#[test] fn autorizacao_vale_uma_vez_e_60_segundos() {
    let (mut o, t0) = (Offers::new(), Instant::now());
    let id = o.offer(vec![entry("a.csv", 10, false)]).files[0].id;
    let t = o.ticket(id, "sess", t0).unwrap();
    assert!(o.redeem(&t, t0 + Duration::from_secs(59)).is_some());
    assert!(o.redeem(&t, t0).is_none());
    let t2 = o.ticket(id, "sess", t0).unwrap();
    assert!(o.redeem(&t2, t0 + TICKET_TTL + Duration::from_millis(1)).is_none());
}
#[test] fn oferta_nova_derruba_a_antiga() {
    let mut o = Offers::new();
    let id = o.offer(vec![entry("a.csv", 1, false)]).files[0].id;
    o.offer(vec![entry("b.csv", 1, false)]);
    assert!(o.ticket(id, "s", Instant::now()).is_none());
}
```
(`entry(name, size, is_dir)` é um auxiliar do teste com `path = PathBuf::from("C:/x").join(name)`.)

- [ ] **Step 2: Rodar e ver falhar** — `cargo test -p remdesk-host-core files` → FAIL (módulo não existe).
- [ ] **Step 3: Implementar** as funções acima. Caracteres proibidos `<>:"/\|?*` e de controle viram `_`, depois de tirar tudo até o último `\` ou `/`; reservados: `CON PRN AUX NUL COM1-9 LPT1-9` (comparando o nome antes do primeiro ponto, sem diferenciar maiúsculas); limite de 200 unidades UTF-16, cortando o nome antes da extensão. A autorização é 32 bytes aleatórios em hexadecimal (`getrandom`, já no pacote).
- [ ] **Step 4: Rodar e ver passar** — mesmo comando → PASS.
- [ ] **Step 5: Commit** — `feat(arquivos): regras de nome, oferta e autorizacao`.

### Task 2: Mensagens da página e do canal com o ajudante, e eco de arquivos

**Files:**
- Modify: `crates/remdesk-host-core/src/proto.rs`, `crates/remdesk-host-core/src/ipc.rs`, `crates/remdesk-host-core/src/clip.rs`

**Interfaces:**
- Consumes: `OfferItem`, `TooBig` (Task 1).
- Produces:
  - `ClientMsg::FileGet { id: u32 }` (`{"t":"file_get","id":3}`) e `ClientMsg::FilesCopy { ids: Vec<u32> }` (`{"t":"files_copy","ids":[1,2]}`, no máximo 100 ids).
  - `ServerMsg::FileOffer { files: Vec<OfferItem>, dirs: u32, too_big: Vec<TooBig> }`, `ServerMsg::FileTicket { id: u32, ticket: String }`, `ServerMsg::FileGone { id: u32 }`, `ServerMsg::FilesCopied { copied: bool }` (`copied: false` = tela de senha à vista).
  - `ToHelper::ClipFiles(Vec<String>)` tipo `0x0A`, caminhos separados por `\0`.
  - `FromHelper::Files(Vec<String>)` tipo `0x85`, mesmo formato; faz parte de um lote, como `Text` e `Binary`.
  - Em `ClipMemory`: `fn from_page_files(&mut self, paths: &[String])` e `fn desktop_files_changed(&mut self, paths: &[String]) -> bool` (`false` só se for exatamente a lista que veio da página por último; depois de responder `false` uma vez, esquece a lista, para uma cópia repetida pelo dono voltar a valer).

- [ ] **Step 1: Testes que falham** — `file_get_e_files_copy_sao_lidos`, `files_copy_com_mais_de_100_ids_e_recusado`, `oferta_vira_json_com_t_file_offer` (proto); `clip_files_e_files_vao_e_voltam` e `caminho_vazio_ou_utf8_invalido_e_recusado` (ipc); `arquivos_da_pagina_nao_voltam_uma_vez` e `mesma_copia_do_dono_vale_de_novo` (clip):
```rust
let mut m = ClipMemory::new();
m.from_page_files(&["C:/a".into()]);
assert!(!m.desktop_files_changed(&["C:/a".into()]));
assert!(m.desktop_files_changed(&["C:/a".into()]));
```
- [ ] **Step 2: Rodar e ver falhar** — `cargo test -p remdesk-host-core` → FAIL (variantes não existem).
- [ ] **Step 3: Implementar** as variantes e a memória.
- [ ] **Step 4: Rodar e ver passar.**
- [ ] **Step 5: Commit** — `feat(arquivos): mensagens novas e eco de arquivos`.

### Task 3: Arquivos na área de transferência do Windows (risco 1, parte do usuário)

**Files:**
- Modify: `crates/remdesk-host/src/clipboard.rs`, `crates/remdesk-host/src/diag.rs`, `crates/remdesk-host/src/main.rs` (comando)

**Interfaces:**
- Produces:
  - `pub fn read_files() -> Option<Vec<PathBuf>>` — `None` sem `CF_HDROP`.
  - `pub fn write_files(paths: &[PathBuf], png: Option<&[u8]>) -> Result<(), String>` — `CF_HDROP` (`DROPFILES` com texto largo), `Preferred DropEffect` = 1 (copiar) e, se `png` vier, o formato registrado `PNG` com os bytes do arquivo.
  - `pub fn set_files_from_page(paths: &[PathBuf])` — chama `write_files` (com os bytes se for um único `.png` de até 20 MB) e `memory().from_page_files(...)`; registra só a quantidade.
  - `remdesk diag-clip --arquivos`: cria em pasta temporária `teste.txt` e `teste.png` (imagem gerada, 64×64), guarda o que está na área de transferência, grava os dois, lê de volta e confere a lista; com `--deixar` não devolve, para o dono colar à mão.

- [ ] **Step 1: Teste que falha** — `clipboard::tests::dropfiles_monta_a_lista_com_dois_zeros` sobre uma função pura `fn dropfiles_bytes(paths: &[PathBuf]) -> Vec<u8>` (cabeçalho de 20 bytes com `pFiles = 20`, `fWide = 1`, caminhos UTF-16 separados por 0 e terminados por dois 0).
- [ ] **Step 2: Rodar e ver falhar** — `cargo test -p remdesk-host --bin remdesk dropfiles` → FAIL.
- [ ] **Step 3: Implementar** `dropfiles_bytes`, `read_files` (`DragQueryFileW`, feature `Win32_UI_Shell` já ligada), `write_files`, `set_files_from_page` e o diagnóstico.
- [ ] **Step 4: Rodar e ver passar**; depois `target\release\remdesk.exe diag-clip --arquivos` → "lista igual: sim" e a área de transferência do dono devolvida (conferir com `Get-Clipboard` antes e depois).
- [ ] **Step 5: Conferência com o dono (programa comum):** `diag-clip --arquivos --deixar`; o dono cola no Explorer (os dois arquivos aparecem) e no Claude do desktop (a imagem é anexada). Anotar o resultado no `AGENTS.md`; se o Claude não aceitar, registrar e seguir (o spec já prevê o recuo).
- [ ] **Step 6: Commit** — `feat(arquivos): arquivos na area de transferencia do Windows`.

### Task 4: Gravar com a conta do dono e a rota de envio

**Files:**
- Create: `crates/remdesk-host/src/userfiles.rs`
- Modify: `crates/remdesk-host/src/server.rs`, `crates/remdesk-host/src/main.rs` (montar a peça em cada modo), `crates/remdesk-host/src/service.rs` (idem)

**Interfaces:**
- Consumes: `sanitize_name`, `unique_name`, `MAX_FILE` (Task 1); `ClientMsg::FilesCopy`, `ServerMsg::FilesCopied` (Task 2); `Injector` (existente).
- Produces:
  - `pub enum FileError { NoUser, NotFolder, TooBig, Io(String) }` com `fn message(&self) -> &'static str` (os textos do spec).
  - `pub trait UserFiles: Send + Sync { fn create_upload(&self, name: &str) -> Result<Box<dyn UploadSink>, FileError>; fn stat(&self, paths: &[PathBuf]) -> Vec<Entry>; fn open_read(&self, path: &Path) -> Result<(std::fs::File, u64), FileError>; }`
  - `pub trait UploadSink: Send { fn write(&mut self, buf: &[u8]) -> Result<(), FileError>; fn finish(self: Box<Self>) -> Result<PathBuf, FileError>; }` — o provisório é apagado no `Drop` se `finish` não rodou.
  - `pub struct PlainFiles { root: Option<PathBuf> }` (programa comum e modo dividido; `root` só nos testes) e `pub struct SessionUserFiles` (serviço: `WTSGetActiveConsoleSessionId` + `WTSQueryUserToken`; abre, cria, renomeia e acha a pasta Downloads com `SHGetKnownFolderPath(FOLDERID_Downloads, token)` se passando pelo token na própria thread, e volta com `RevertToSelf`; sem usuário → `NoUser`).
  - `Injector::set_clipboard_files(&mut self, paths: Vec<PathBuf>)` (padrão: nada); no `RealInjector` pela fila das teclas para `clipboard::set_files_from_page`; no injetor remoto por `ToHelper::ClipFiles`; o ajudante chama `set_files_from_page` e descarta na tela de senha, como o texto.
  - `AppState::new(..., files: Arc<dyn UserFiles>)` (argumento novo) e a rota `POST /api/files` com `DefaultBodyLimit::disable()`, cabeçalhos `X-RemDesk-Token` (código da sessão) e `X-RemDesk-Name` (nome em `encodeURIComponent`); resposta `200 {"id":n,"name":"<nome gravado>"}`; as gravações da sessão ficam numa tabela id → caminho, que `files_copy` usa e que se esvazia quando a sessão muda.
  - A conexão de trabalho trata `FilesCopy`: tela de senha à vista → `FilesCopied { copied: false }`; senão `set_clipboard_files` com os caminhos dos ids conhecidos e `FilesCopied { copied: true }`.

- [ ] **Step 1: Testes que falham** (em `server.rs`, com `FakeDesk` e `PlainFiles` numa pasta temporária):
  - `envio_grava_em_remdesk_com_o_nome_limpo` — corpo de 3 bytes, nome `a:b.txt` → arquivo `RemDesk\a_b.txt` com os 3 bytes; resposta 200.
  - `envio_repetido_ganha_numero` — dois envios `a.txt` → `a.txt` e `a (2).txt`.
  - `envio_sem_sessao_valida_e_401` e `envio_sem_origin_e_403`.
  - `envio_acima_do_limite_e_413_e_nao_sobra_parte` — `Content-Length` de `MAX_FILE + 1` → 413 sem ler o corpo; e um corpo que passa de `MAX_FILE` sem `Content-Length` → 413, pasta sem `.remdesk-parte` (o teste troca o limite por um valor pequeno pelo mesmo `AtomicU64` que já encurta o `quiet_ms`).
  - `envio_interrompido_nao_deixa_parte` — corpo em pedaços que termina com erro → nenhum arquivo na pasta.
  - `outro_aparelho_assume_e_o_envio_para` — login novo durante o envio → o envio termina com erro e não sobra parte.
  - `files_copy_poe_na_area_de_transferencia` e `files_copy_na_tela_de_senha_nao_copia` (o `FakeDesk` registra o `set_clipboard_files` e já tem o ambiente à vista falso).
  - `pasta_remdesk_que_e_atalho_e_recusada` — `RemDesk` criada como junção para outra pasta (`cmd /c mklink /J`, que não pede administrador) → `NotFolder`, nada gravado no destino da junção.
- [ ] **Step 2: Rodar e ver falhar** — `cargo test -p remdesk-host --bin remdesk envio` → FAIL.
- [ ] **Step 3: Implementar** `userfiles.rs`, a rota, a tabela de gravações e o `FilesCopy`. O corpo é lido como fluxo (`Body::into_data_stream`), gravado em pedaços pelo `spawn_blocking`; entre pedaços, confere que a sessão ainda é a atual. Registro: `arquivo recebido: N bytes` / `envio interrompido` (sem nome).
- [ ] **Step 4: Rodar e ver passar**; `cargo test -p remdesk-host -p remdesk-host-core` inteiro verde; `cargo clippy -p remdesk-host --all-targets -- -D warnings` limpo.
- [ ] **Step 5: Commit** — `feat(arquivos): envio ao desktop com a conta do dono`.

### Task 5: Oferta do desktop e o download

**Files:**
- Modify: `crates/remdesk-host/src/pipeline.rs`, `crates/remdesk-host/src/helper.rs`, `crates/remdesk-host/src/ipc.rs`, `crates/remdesk-host/src/server.rs`

**Interfaces:**
- Consumes: `Offers`, `Entry` (Task 1); `FromHelper::Files`, `ServerMsg::FileOffer/FileTicket/FileGone`, `ClientMsg::FileGet`, `ClipMemory::desktop_files_changed` (Task 2); `read_files` (Task 3); `UserFiles` (Task 4).
- Produces:
  - `ClipSource::read` passa a devolver `Option<ClipContent>` com `pub enum ClipContent { Text(String), Files(Vec<PathBuf>) }` (arquivos têm a frente quando há `CF_HDROP`); `ClipSource::files_changed(&mut self, paths: &[PathBuf]) -> bool`.
  - `Out::Files(Vec<PathBuf>)` no lote do vídeo; o ajudante o manda como `FromHelper::Files`; o `RemoteDesk` o devolve como `Out::Files`.
  - A escrita da conexão, ao ver `Out::Files`, passa os caminhos à conexão de trabalho, que pergunta ao `UserFiles::stat`, registra em `Offers` (uma por `AppState`, esvaziada quando a sessão muda) e manda `FileOffer`.
  - `FileGet { id }` → `FileTicket { id, ticket }` ou `FileGone { id }`.
  - `GET /api/files/{ticket}` → `200` com o arquivo em fluxo, `Content-Disposition: attachment; filename*=UTF-8''<nome em percent-encoding>`, `Content-Length`, `Content-Type: application/octet-stream`; autorização inválida, usada ou vencida → `404 {"error":"Este download expirou; clique em Baixar de novo."}`; arquivo sumido → `410 {"error":"O arquivo não existe mais no desktop."}`. Para no meio se a sessão da autorização deixar de valer (outro aparelho assumiu).

- [ ] **Step 1: Testes que falham:**
  - pipeline: `copia_de_arquivos_vira_out_files`, `arquivos_que_vieram_da_pagina_nao_voltam`, `mesma_copia_depois_de_fechar_volta` (Review Focus 3), `nada_de_arquivos_na_tela_de_senha`, `o_que_ja_estava_copiado_ao_conectar_nao_vai`.
  - ipc: `files_no_lote_passa_pelo_canal`.
  - server: `oferta_chega_com_pastas_e_grandes_separados`, `download_com_autorizacao_entrega_o_arquivo_e_o_nome` (bytes iguais e `filename*` com acento), `autorizacao_usada_ou_vencida_e_404`, `arquivo_apagado_depois_da_oferta_e_410` (Review Focus 4), `download_para_quando_outro_aparelho_assume`, `download_nao_pede_origin` e `download_de_fora_do_tailscale_e_403`.
- [ ] **Step 2: Rodar e ver falhar** — `cargo test -p remdesk-host --bin remdesk` → FAIL.
- [ ] **Step 3: Implementar.** O `RealClip` passa a ler arquivos com `clipboard::read_files`; registro `oferta: N arquivos, X bytes` (sem nomes).
- [ ] **Step 4: Rodar e ver passar**; suíte da fase 2 e clippy limpos.
- [ ] **Step 5: Commit** — `feat(arquivos): oferta do desktop e download`.

### Task 6: A página

**Files:**
- Modify: `crates/remdesk-host/assets/index.html`, e o teste `pagina_tem_os_textos_da_secao_7` em `server.rs` (acrescentar os textos novos).

**Interfaces:**
- Consumes: as rotas e mensagens das Tasks 4 e 5.
- Produces (comportamento):
  - `dragover` e `drop` no `document` sempre com `preventDefault()`; ao arrastar, uma camada "Solte para enviar ao desktop"; soltar pasta mostra "Pastas não passam: compacte em .zip antes.".
  - Menu ⋯ → "Enviar arquivo ao desktop" (abre um `<input type="file" multiple>` escondido).
  - Envio um de cada vez por `XMLHttpRequest` (por causa do `upload.onprogress`), com faixa "Enviando <nome>: <n>%" e "Cancelar" (`abort()`); acima de 100 MB recusa sem enviar, com o texto do spec. No fim do lote manda `files_copy` e mostra o texto do spec conforme `FilesCopied.copied`.
  - Depois de um lote com cópia, `ultimoClip = (await leClip()) ?? ultimoClip` (o texto do notebook naquele momento conta como já mandado: o Ctrl+V seguinte cola os arquivos).
  - `FileOffer` → faixa "<nome> (<tamanho>) copiado no desktop" ou "<N> arquivos copiados no desktop (<tamanho>)", com "Baixar" e "×"; avisos de pasta e de grandes na mesma faixa. "Baixar" pede `file_get` de cada id, um de cada vez, e para cada `FileTicket` clica num `<a href="/api/files/<ticket>" download>` criado na hora. `FileGone` → "O arquivo não existe mais no desktop.".
  - Com a tela de senha à vista (`#seguro`), o arrastar e o item do menu mostram "Desbloqueie o desktop para passar arquivos." sem enviar; resposta `NoUser` do servidor mostra "Entre na conta do Windows para passar arquivos.".
  - Tamanhos mostrados como "2 MB", "512 KB", "1,5 MB".

- [ ] **Step 1: Teste que falha** — acrescentar a `pagina_tem_os_textos_da_secao_7` os textos "Enviar arquivo ao desktop", "Solte para enviar ao desktop", "Pastas não passam: compacte em .zip antes.", "Desbloqueie o desktop para passar arquivos.", "Baixar".
- [ ] **Step 2: Rodar e ver falhar** — `cargo test -p remdesk-host --bin remdesk pagina_tem_os_textos` → FAIL.
- [ ] **Step 3: Implementar** na página.
- [ ] **Step 4: Rodar e ver passar**; extrair o `<script>` e `node --check` → sem erro; conferir no navegador embutido em modo de desenvolvimento (`remdesk run --config <teste> --data-dir <teste>`, senha de teste aleatória numa pasta à parte, apagada no fim): arrastar não sai da página, enviar um arquivo pequeno chega na pasta de teste, a oferta aparece ao copiar um arquivo no desktop e o download baixa. Nada de arquivo do dono.
- [ ] **Step 5: Commit** — `feat(arquivos): pagina envia, mostra progresso e baixa`.

### Task 7: Aceite com o dono

**Files:**
- Modify: `AGENTS.md`, este plano (caixas), o spec se algo mudar.

- [ ] **Step 1:** Pedir ao dono "pode reinstalar?" e reinstalar o serviço (elevado, `remdesk.exe install`), conferindo o programa instalado igual ao compilado.
- [ ] **Step 2:** Risco 2 primeiro, sozinho: um envio pequeno pelo notebook chega em `Downloads\RemDesk` **da conta do dono** (não em `C:\Windows\System32\config\systemprofile`), com dono do arquivo = `airod` (`Get-Acl`).
- [ ] **Step 3:** Os 9 testes da seção 9 do spec, um por vez, uma instrução curta de cada vez, pelo notebook e pelo S25. O teste 2 é o risco 1 com o serviço (ajudante da conta do sistema). No teste 5, conferir também o risco 3: baixar em tela cheia não derruba a conexão de trabalho; anotar se sai da tela cheia.
- [ ] **Step 4:** Revisão independente do ramo (uma só, no fim da funcionalidade grande); corrigir o que for grave com teste que falha antes; reinstalar de novo só com outro "pode reinstalar".
- [ ] **Step 5:** Registrar no `AGENTS.md` (o que passou, o que não foi conferido) e commitar; perguntar ao dono antes de avançar o `main`.

---

## Emenda (spec seção 12)

### Task 8: Leitor de arquivos copiados na conta do dono

**Files:** `crates/remdesk-host/src/clipreader.rs` (novo), `pipeline.rs`, `helper.rs`, `ipc.rs`, `server.rs`, `userfiles.rs`, `main.rs`; `crates/remdesk-host-core/src/ipc.rs`.

**Interfaces:**
- `Out::ClipProbe` e `FromHelper::ClipProbe` (tipo `0x86`, sem corpo): "a área de transferência mudou e o ajudante não leu nada".
- `UserFiles::copied_files(&self) -> Result<Vec<PathBuf>, FileError>`: no programa comum, `clipboard::read_files`; no serviço, o leitor.
- `remdesk clip-reader`: escreve na saída padrão os caminhos copiados, um por linha, em UTF-8, e sai (0 com lista, 1 sem lista).
- `clipreader::run_as_user(token) -> Result<Vec<PathBuf>, String>`: `CreateProcessAsUserW` com `lpDesktop = winsta0\default`, saída por cano anônimo herdado, 3 s e 1 MB no máximo; mata o leitor se passar do tempo.
- No servidor: `ClipProbe` → tarefa à parte: `copied_files`, eco pela memória do servidor (`ClipMemory::desktop_files_changed`, que `files_copy` alimenta com `from_page_files`), `stat`, oferta.

- [ ] Testes: `mudanca_que_nao_le_nada_avisa_o_servico` (pipeline), `clip_probe_vai_e_volta` (ipc), `aviso_sem_leitura_usa_o_leitor_e_oferece` e `arquivos_que_vieram_da_pagina_nao_voltam_pelo_leitor` (servidor, com `UserFiles` falso), `saida_do_leitor_vira_caminhos` (parser puro da saída).
- [ ] Implementar; suíte da fase 2 e clippy limpos; commit.

### Task 9: Sem limite de tamanho

- [ ] `MAX_FILE` passa a `u64::MAX` (o teste ainda diminui por `set_max_file`); a página não recusa mais por tamanho; os textos "o limite é 100 MB" saem. Testes atualizados; commit.

### Task 10: Reinstalar e terminar o aceite

- [ ] Com o "pode reinstalar" do dono: primeiro o teste 5 (Ctrl+C no Explorer → faixa → Baixar), depois os testes 6 a 9 do spec, e um arquivo maior que 100 MB.
