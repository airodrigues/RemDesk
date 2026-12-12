# Copiar e colar texto (área de transferência) — plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. **Neste projeto a execução é nativa** (regra do dono): superpowers:executing-plans.

**Goal:** Texto copiado num lado (notebook, S25 ou desktop) cola no outro, nas duas direções, automático no notebook e por botão no S25.

**Architecture:** A página manda o texto da área de transferência do aparelho como mensagem **binária** nova da conexão de trabalho; o servidor o entrega ao injetor (`Injector::set_clipboard`), pelo mesmo caminho ordenado das teclas, e o injetor (no programa comum) ou o ajudante (no serviço, por `ToHelper::Clip`) põe no Windows. No sentido contrário, a thread de vídeo vigia o número de sequência da área de transferência e põe o texto novo no lote como mensagem binária; a página escreve no aparelho. Uma memória do processo (`ClipMemory`) guarda o último texto que passou para não haver eco.

**Tech Stack:** Rust (`remdesk-host-core`, `remdesk-host`, pacote `windows` já usado), página `assets/index.html` (Clipboard API do navegador).

**Spec:** `docs/superpowers/specs/2026-12-12-remdesk-area-de-transferencia-design.md`

## Global Constraints

- Código do zero; RustDesk só como referência.
- Nenhuma biblioteca nova. Recursos novos do pacote `windows` (por exemplo `Win32_System_DataExchange`, `Win32_System_Memory`) são permitidos; conferir com `cargo tree` que nada GPL/AGPL entrou.
- Limite: **1 MB de texto em UTF-8 (`1 << 20` bytes)** por vez, nas duas direções. Os limites atuais (`MAX_TEXT_MSG` = 16 KB, `MAX_TEXT_CHARS` = 256) **não mudam**.
- **Ao conectar, nada é mandado** do desktop: só mudanças com a conexão aberta.
- **Sem eco:** um texto que acabou de vir da página não volta para ela.
- **Quem ganha quando os dois mudaram com o dono fora da página: o notebook.**
- Ao pôr no desktop, quebras de linha viram `\r\n`.
- Nas telas seguras (`View::secure`), nada é lido nem escrito na área de transferência; o que chegar é descartado.
- Registros anotam só "texto de N bytes", **nunca o conteúdo**.
- Testes nunca tocam a área de transferência de verdade do dono, salvo o diagnóstico `remdesk diag-clip`, que salva e devolve o texto que estava lá.
- Mensagens ao dono em português; o caminho de teclas, mouse e vídeo não pode ficar mais lento.

## Review Focus

1. **Texto exatamente no limite e caractere de vários bytes no fim:** 1 MB passa, 1 MB + 1 byte não; nunca cortar no meio de um caractere (testes na Tarefa 1).
2. **Área de transferência ocupada por outro programa** (`OpenClipboard` falha): tentar de novo algumas vezes por até ~100 ms e desistir sem travar a thread de teclas nem derrubar nada (Tarefa 2, conferido no `diag-clip`).
3. **Ctrl+V seguido de digitação rápida:** o texto chega antes do Ctrl+V e nenhuma tecla é perdida nem trocada de ordem enquanto a página lê o notebook (Tarefas 4 e 5).
4. **Área de transferência com imagem ou arquivo, sem texto:** nada é mandado, nada quebra (teste na Tarefa 3).
5. **Programa que regrava o mesmo texto várias vezes** (gerenciador de área de transferência): só textos diferentes do último que passou são mandados (teste na Tarefa 3).

---

### Task 1: Mensagens, limite e memória contra eco (núcleo)

**Files:**
- Create: `crates/remdesk-host-core/src/clip.rs` (e `pub mod clip;` em `lib.rs`)
- Modify: `crates/remdesk-host-core/src/proto.rs`, `crates/remdesk-host-core/src/ipc.rs`

**Interfaces:**
- Produces:
  - `proto::MAX_CLIP: usize = 1 << 20`
  - `proto::clip_frame(text: &str) -> Vec<u8>` — binário com o cabeçalho de 10 bytes já usado (`with_header(KIND_CLIP = 4, 0, 0, bytes)`).
  - `proto::parse_client_binary(b: &[u8]) -> Result<ClientBin, ProtoError>` com `pub enum ClientBin { Clip(String) }`: mesmo cabeçalho de 10 bytes, tipo 4, texto UTF-8 válido de até `MAX_CLIP` bytes; acima → `TooBig`; outro tipo, cabeçalho curto ou UTF-8 inválido → `Malformed`.
  - `ServerMsg::ClipTooBig { bytes: u64 }` (JSON `{"t":"clip_too_big","bytes":N}`).
  - `clip::to_windows_newlines(s: &str) -> String`
  - `clip::ClipMemory` com `new() -> Self`, `fn from_page(&mut self, text: &str)` (anota o que foi posto no desktop) e `fn desktop_changed(&mut self, text: &str) -> bool` (true = mandar à página; anota).
  - `ipc::ToHelper::Clip(String)`, tipo `0x09`, carga = UTF-8.

- [x] **Step 1: Write the failing tests**

Em `proto.rs`:
```rust
#[test]
fn texto_da_area_de_transferencia_vai_e_volta_em_binario() {
    let f = clip_frame("ação 😀\r\nlinha 2");
    assert_eq!(parse_client_binary(&f), Ok(ClientBin::Clip("ação 😀\r\nlinha 2".into())));
}
#[test]
fn area_de_transferencia_aceita_1_mb_e_recusa_um_byte_a_mais() {
    assert!(parse_client_binary(&clip_frame(&"a".repeat(MAX_CLIP))).is_ok());
    assert_eq!(parse_client_binary(&clip_frame(&"a".repeat(MAX_CLIP + 1))), Err(ProtoError::TooBig));
}
#[test]
fn binario_fora_do_formato_e_recusado() {
    assert_eq!(parse_client_binary(&[4, 0, 0]), Err(ProtoError::Malformed));
    let mut f = clip_frame("x"); f[0] = 1;
    assert_eq!(parse_client_binary(&f), Err(ProtoError::Malformed));
    let mut f = clip_frame("x"); f.push(0xff);
    assert_eq!(parse_client_binary(&f), Err(ProtoError::Malformed));
}
#[test]
fn aviso_de_texto_grande_demais() {
    assert_eq!(serde_json::to_string(&ServerMsg::ClipTooBig { bytes: 5 }).unwrap(), r#"{"t":"clip_too_big","bytes":5}"#);
}
```
Em `clip.rs`:
```rust
#[test]
fn quebras_de_linha_viram_as_do_windows() {
    assert_eq!(to_windows_newlines("a\nb\r\nc\n"), "a\r\nb\r\nc\r\n");
    assert_eq!(to_windows_newlines("sem quebra"), "sem quebra");
}
#[test]
fn o_que_veio_da_pagina_nao_volta() {
    let mut m = ClipMemory::new();
    m.from_page("x\r\ny");
    assert!(!m.desktop_changed("x\r\ny"));
    assert!(m.desktop_changed("novo"));
}
#[test]
fn o_mesmo_texto_do_desktop_vai_uma_vez_so() {
    let mut m = ClipMemory::new();
    assert!(m.desktop_changed("a"));
    assert!(!m.desktop_changed("a"));
    assert!(m.desktop_changed("b"));
    assert!(m.desktop_changed("a"));
}
```
Em `ipc.rs`: teste de ida e volta de `ToHelper::Clip("ação 😀".into())` (encode → leitor de quadros → decode) e `0x09` com UTF-8 inválido → `Malformed`.

- [x] **Step 2: Run to verify they fail**

Run: `cargo test -p remdesk-host-core`
Expected: erro de compilação (nomes novos não existem).

- [x] **Step 3: Implement the interfaces above**

`ClipMemory` guarda `last: Option<String>`; `desktop_changed` devolve `last != Some(text)` e então anota.

- [x] **Step 4: Run to verify they pass**

Run: `cargo test -p remdesk-host-core` → todos passam; `cargo clippy -p remdesk-host-core --all-targets -- -D warnings` limpo.

- [x] **Step 5: Commit** — `feat(clip): mensagens, limite de 1 MB e memoria contra eco`

### Task 2: A área de transferência do Windows

**Files:**
- Create: `crates/remdesk-host/src/clipboard.rs` (e `mod clipboard;` em `main.rs`)
- Modify: `crates/remdesk-host/Cargo.toml` (recursos do `windows`), `crates/remdesk-host/src/diag.rs`, `crates/remdesk-host/src/main.rs` (comando `diag-clip`)

**Interfaces:**
- Produces:
  - `clipboard::sequence() -> u32` (`GetClipboardSequenceNumber`)
  - `clipboard::read_text() -> Option<String>` (`CF_UNICODETEXT`; `None` sem texto ou se não abrir)
  - `clipboard::write_text(text: &str) -> Result<(), String>` — põe o texto **como veio** (quem chama já converteu as quebras); dono da área de transferência = uma janela só de mensagens (`HWND_MESSAGE`) criada pela própria função, porque com dono nulo o `SetClipboardData` pode falhar.
  - `clipboard::MEMORY: std::sync::Mutex<ClipMemory>` (uma por processo; o vigia e o injetor do mesmo processo a dividem).
  - `clipboard::set_from_page(text: &str)` — converte com `to_windows_newlines`, anota em `MEMORY.from_page`, chama `write_text`; erro vai ao registro só com o tamanho.
- `OpenClipboard` que falha é tentado de novo até 10 vezes, com 10 ms entre elas.

- [x] **Step 1: Write `remdesk diag-clip`** (em `diag.rs`): guarda o texto atual (`read_text`), escreve `"RemDesk ação 😀\r\nlinha 2"`, lê de volta e compara, confere que `sequence()` mudou, escreve ~900 KB e lê de volta, devolve o texto original (ou esvazia, se não havia texto). Imprime só "igual: true/false" e tamanhos, nunca o conteúdo do dono.

- [x] **Step 2: Run it before the implementation**

Run: `cargo build -p remdesk-host` → erro de compilação (o módulo não existe).

- [x] **Step 3: Implement `clipboard.rs`**

- [x] **Step 4: Run the diagnostic on the desktop**

Run: `./target/debug/remdesk.exe diag-clip`
Expected: as duas comparações "igual: true", a sequência mudou, e no fim a área de transferência do dono está como antes (conferir com `Get-Clipboard` antes e depois, comparando só o tamanho).

- [x] **Step 5: Commit** — `feat(clip): area de transferencia do Windows e diagnostico`

### Task 3: Desktop → página (o vigia na thread de vídeo)

**Files:**
- Modify: `crates/remdesk-host/src/pipeline.rs` (`Video`, `RealDesk`, `fake`), `crates/remdesk-host/src/helper.rs` (liga o vigia de verdade no vídeo do ajudante)

**Interfaces:**
- Consumes: `proto::clip_frame`, `proto::MAX_CLIP`, `ServerMsg::ClipTooBig`, `clipboard::{sequence, read_text, MEMORY}`.
- Produces:
  - `pub trait ClipSource: Send { fn sequence(&mut self) -> u32; fn read(&mut self) -> Option<String>; fn changed(&mut self, text: &str) -> bool; }` — o de verdade (`RealClip`) usa `clipboard::*` e `MEMORY.desktop_changed`; o falso (`fake::FakeClip`) guarda uma sequência e um texto que o teste muda, com uma `ClipMemory` própria.
  - `Video::with_clip(self, c: Box<dyn ClipSource>) -> Self` (sem vigia por padrão).
- Regra: guarda a sequência ao nascer (nada vai ao conectar); a cada `CLIP_POLL` = 250 ms, se a tela não é segura e a sequência mudou, lê; texto com até `MAX_CLIP` bytes e `changed` = true → `Out::Binary(clip_frame(..))` no próximo lote; maior → `ServerMsg::ClipTooBig { bytes }` (uma vez por mudança). O registro anota "área de transferência: texto de N bytes".

- [x] **Step 1: Write the failing tests** (no módulo de testes do `pipeline.rs`, com `FakeSource`/`FakeClip`):
  - `area_de_transferencia_nao_vai_ao_conectar`: o falso já tem texto e sequência 5 antes do `Video` nascer; depois de vários lotes, nenhum item é `clip_frame`.
  - `texto_novo_do_desktop_vai_no_lote`: muda para sequência 6, texto "oi"; após 250 ms simulados, um lote traz `clip_frame("oi")`.
  - `mesmo_texto_regravado_vai_uma_vez`: sequência muda duas vezes com o mesmo "oi"; só um `clip_frame`.
  - `sem_texto_nao_manda_nada`: sequência muda, `read` = `None`; nenhum item.
  - `tela_segura_nao_le`: `View::secure` = true, sequência muda; nenhum item e `read` não foi chamado.
  - `texto_grande_demais_vira_aviso`: texto com `MAX_CLIP + 1` bytes → `{"t":"clip_too_big","bytes":1048577}` e nenhum `clip_frame`.

- [x] **Step 2: Run to verify they fail** — `cargo test -p remdesk-host --bin remdesk area_de_transferencia` → erro de compilação.

- [x] **Step 3: Implement** `ClipSource`, `with_clip`, a verificação dentro de `Video::poll`/`ready` respeitando a porta do lote (o texto espera o lote anterior sair, como o resto), e `RealDesk::start` e o vídeo do ajudante usando `with_clip(Box::new(RealClip))`.

- [x] **Step 4: Run** — `cargo test -p remdesk-host -p remdesk-host-core` passa; clippy limpo.

- [x] **Step 5: Commit** — `feat(clip): desktop manda o texto novo a pagina`

### Task 4: Página → desktop (servidor, injetor e ajudante)

**Files:**
- Modify: `crates/remdesk-host/src/pipeline.rs` (`Injector`, `RealInjector`, `FakeInjector`), `crates/remdesk-host/src/server.rs`, `crates/remdesk-host/src/ipc.rs` (injetor remoto), `crates/remdesk-host/src/helper.rs`

**Interfaces:**
- Consumes: `proto::parse_client_binary`, `ClientBin::Clip`, `ToHelper::Clip`, `clipboard::set_from_page`.
- Produces: `Injector::set_clipboard(&mut self, text: String)` com corpo padrão vazio. `RealInjector` roda `clipboard::set_from_page` na mesma thread presa ao ambiente à vista, na fila das teclas. O injetor remoto manda `ToHelper::Clip(text)` pelo mesmo canal das teclas. O ajudante, ao receber `ToHelper::Clip`, descarta se a tela à vista é segura e senão chama o `set_clipboard` do seu injetor de verdade.
- Servidor: `Message::Binary` → `parse_client_binary`; `Clip(t)` → `c.inj.set_clipboard(t)`; `TooBig` e `Malformed` são **ignorados** (não derrubam a conexão: o dono pode ter copiado algo enorme por engano).

- [x] **Step 1: Write the failing tests**
  - `server.rs`: `texto_colado_chega_antes_do_ctrl_v`: pela conexão de teste (`serve_dev`/`open_ws`), manda o binário `clip_frame("ação")` e depois as teclas Ctrl e V; o `FakeInjector` (que passa a registrar `set_clipboard` na mesma lista, como um item marcado) mostra o texto antes do primeiro evento de tecla do V.
  - `server.rs`: `texto_grande_demais_da_pagina_e_ignorado`: binário de `MAX_CLIP + 1` bytes; a conexão continua aberta (um `ping` depois recebe `pong`) e nada chega ao injetor.
  - `helper.rs` (ou `ipc.rs`, onde houver o teste do injetor remoto): `ToHelper::Clip` sai pelo mesmo canal e na ordem certa em relação a `ToHelper::Inject`.

- [x] **Step 2: Run to verify they fail** — `cargo test -p remdesk-host --bin remdesk texto_` → erro de compilação ou falha.

- [x] **Step 3: Implement**

- [x] **Step 4: Run** — `cargo test -p remdesk-host -p remdesk-host-core` passa; clippy e fmt limpos.

- [x] **Step 5: Commit** — `feat(clip): pagina manda o texto ao desktop antes do Ctrl+V`

### Task 5: A página

**Files:**
- Modify: `crates/remdesk-host/assets/index.html`; teste de textos em `server.rs` (o que confere que os textos novos estão na página).

**Regras (o código é livre):**
- `ultimo`: o último texto que passou, em qualquer direção.
- **Ao receber** `clip_frame` do desktop: `ultimo = texto`; tenta `navigator.clipboard.writeText`; se falhar (página sem foco), guarda em `pendente`.
- **Ao voltar o foco** (`focus` da janela / `visibilitychange` para visível): lê `readText`; se diferente de `ultimo` → manda `clip_frame` ao desktop, `ultimo = texto`, descarta `pendente` (o notebook ganha); se igual e há `pendente` → escreve `pendente` no notebook.
- **Ctrl+V e Shift+Insert:** antes de mandar as teclas, lê e manda se mudou; enquanto lê, as teclas seguintes esperam numa fila e saem na ordem (nenhuma se perde). Se a leitura falhar, as teclas saem do mesmo jeito.
- Texto maior que 1 MB (medido em UTF-8): não manda; mostra uma linha "Texto grande demais para passar: N MB (o limite é 1 MB)." O mesmo texto ao receber `clip_too_big` do desktop.
- Leitura negada pelo navegador: uma linha, uma vez por conexão: "O navegador não deixou ler a área de transferência: libere em Permissões do site → Área de transferência."
- Menu ⋯: **"Colar no desktop"** (lê, manda e em seguida Ctrl+V pelo caminho normal de teclas) e **"Copiar do desktop"** (escreve no aparelho o último texto vindo do desktop; sem nenhum, a linha "Nada copiado no desktop desde que a conexão abriu.").
- Nunca mostrar o conteúdo copiado no diagnóstico; no máximo "último texto: N bytes".

- [x] **Step 1: Add the new texts to the test that checks the page texts** → falha.
- [x] **Step 2: Implement** → o teste passa; `node --check` no script extraído não acusa erro.
- [x] **Step 3: Check in the built-in browser** (modo de desenvolvimento, senha de teste em pasta temporária): o menu ⋯ tem os dois itens; um `clip_frame` vindo do falso chega sem erro no console. (A leitura real da área de transferência depende do dono, Tarefa 6.)
- [x] **Step 4: Commit** — `feat(clip): pagina copia e cola nas duas direcoes`

### Task 6: Aceite com o dono e entrega

- [x] **Step 1:** `cargo test -p remdesk-host -p remdesk-host-core`, clippy e fmt limpos; `cargo tree` sem GPL/AGPL.
- [x] **Step 2: [AUTORIZAÇÃO]** reinstalar o serviço com a versão nova (`remdesk install` elevado; o dono clica "Sim").
- [x] **Step 3:** O dono faz, pelo notebook e um por vez, os aceites 1 a 8 do design; anotar cada resultado.
- [x] **Step 4:** Atualizar `AGENTS.md` (estado, decisões, onde ficam as coisas: `clip.rs`, `clipboard.rs`) e commitar; perguntar ao dono antes de avançar o `main`.
