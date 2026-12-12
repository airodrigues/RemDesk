# Escala do notebook — plano de implementação

> **Para quem executar:** execução **nativa** (regra do dono: o próprio agente implementa, tarefa por tarefa, sem subagentes). Passos com caixas (`- [ ]`). Escreva o teste antes do código.

**Objetivo:** ao conectar pelo notebook, os dois monitores do desktop vão à escala do notebook (150%), sem mudar a resolução; ao fim da sessão (ou numa falha), voltam ao valor exato de antes.

**Arquitetura:** a regra fica em código puro no núcleo (`scale.rs`: degraus, alvo, plano de troca e de volta, e o que se quer a cada instante). No programa, um "guardião da escala" (`scalekeeper.rs`) roda um laço de 2 s, independente da rede, que compara o que se quer com o arquivo `escala-antes.json` e manda trocar. A troca em si (`displayscale.rs`) usa a interface não documentada `DisplayConfigGetDeviceInfo`/`SetDeviceInfo` (tipos −3 e −4); no serviço ela roda num processo curto `remdesk display-scale` aberto **com a conta do dono** (como o `clip-reader`).

**Tecnologia:** Rust, crate `windows` 0.101 (acrescentar a feature `Win32_Devices_Display`; nenhuma biblioteca nova), axum, página em JavaScript sem bibliotecas.

**Design:** `docs/superpowers/specs/2026-12-12-remdesk-escala-do-notebook-design.md` (aprovado em 2026-12-12). Ler junto.

## Restrições globais

- Testes: `cargo test -p remdesk-host -p remdesk-host-core` (nunca `--workspace`: abre avisos do firewall). `cargo clippy -p remdesk-host -p remdesk-host-core --all-targets -- -D warnings` e `cargo fmt --check` limpos nesses pacotes.
- Nada é instalado nem reinstalado sem o "pode reinstalar" do dono na hora. Trocar a escala de verdade neste desktop (diagnóstico, modo de desenvolvimento) também pede o ok do dono na hora (ele já deu para o teste rápido, não em geral).
- Nenhum código do RustDesk. A interface −3/−4 é escrita do zero a partir da descrição das estruturas.
- O registro do programa nunca grava conteúdo nem nomes; para a escala, só porcentagem, quantos monitores e códigos.
- Escada de degraus do Windows (exata): `100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500`. A recomendada de um monitor fica no índice `−min_rel`.
- A volta grava o **valor relativo cru** de antes (o monitor 2 deste desktop guarda −4, abaixo do mínimo −2).
- Arquivo do "antes": `<pasta de dados>\escala-antes.json` (`C:\ProgramData\RemDesk` no serviço; `%LOCALAPPDATA%\RemDesk` ou `--data-dir` no programa comum). Gravado **antes** de trocar; nunca regravado no campo `before_rel` enquanto existe; apagado só depois de uma volta que deu certo.
- Textos da página (exatos): `Escala do notebook: ligada (150%)` (com a porcentagem aplicada), `Escala do notebook: desligada`, `Encerrar sessão`, `Não foi possível ajustar a escala do desktop.`
- **Mudança em relação ao design, a confirmar pelo dono:** o design dizia que nas telas de senha nada é aplicado. O plano só exige alguém entrado na conta: com o desktop bloqueado, o ajuste também é aplicado (é um ajuste da conta dele, inofensivo, e a volta já acontece bloqueada). Na tela de login (ninguém na conta) nada muda.
- Prazo de volta: o mesmo `RECONNECT_GRACE` (300 s) de `session.rs`. Espera por um pedido depois de um login: 15 s. Nova tentativa depois de falha: 30 s.

## Pontos de atenção da revisão

1. **Outro aparelho assume (o S25) com o notebook ajustado:** a escala volta; se for o próprio notebook entrando de novo com senha, **não** há volta-e-troca (as janelas não pulam duas vezes). Teste em `Want` (Tarefa 2) e no servidor (Tarefa 5).
2. **Arquivo do "antes" ilegível** (disco, edição à mão): o programa não cai, não aplica por cima de um original perdido; renomeia para `escala-antes.ilegivel.json`, anota e segue sem arquivo. Teste na Tarefa 4.
3. **Monitor que sumiu** entre a troca e a volta (cabo solto): os outros voltam; o arquivo é apagado. Teste na Tarefa 1 (`plan_restore`) e na 4.
4. **`devicePixelRatio` estranho** (0, negativo, NaN, 7,0): nunca pânico; alvo limitado ao máximo de cada monitor. Teste na Tarefa 1.
5. **Serviço parado no meio de um ajuste** (reinstalar): a volta roda antes de o serviço dizer "parado". Teste na Tarefa 4 (`release`) e conferência no aceite.

---

### Tarefa 1: regra pura da escala (`scale.rs`)

**Arquivos:**
- Criar: `crates/remdesk-host-core/src/scale.rs` (testes no próprio arquivo)
- Mudar: `crates/remdesk-host-core/src/lib.rs` (`pub mod scale;`)

**Interfaces (produz):**
```rust
pub const STEPS: [u32; 12];
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonScale { pub id: String, pub name: String, pub min_rel: i32, pub cur_rel: i32, pub max_rel: i32 }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetRel { pub id: String, pub rel: i32 }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeforeMon { pub id: String, pub before_rel: i32, pub applied_rel: i32 }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before { pub sid: String, pub mons: Vec<BeforeMon> }
pub fn target_pct(dpr: f64, touch: bool, on: bool) -> Option<u32>;
pub fn pct_of(m: &MonScale, rel: i32) -> u32;
pub fn rel_for(m: &MonScale, pct: u32) -> i32;
pub fn plan_apply(mons: &[MonScale], before: Option<&Before>, sid: &str, target: u32) -> (Option<Before>, Vec<SetRel>);
pub fn plan_restore(mons: &[MonScale], before: &Before) -> Vec<SetRel>;
```
`id` é o caminho do monitor (`monitorDevicePath`), estável entre reinícios; `name` é `\\.\DISPLAYn`, só para o registro.

- [ ] **Passo 1: testes que falham**

Com os monitores deste desktop: `m1 = MonScale{id:"m1", name:"\\\\.\\DISPLAY1", min_rel:0, cur_rel:0, max_rel:5}` e `m2 = {id:"m2", min_rel:-2, cur_rel:-4, max_rel:2}`.

```rust
#[test] fn alvo_segue_a_escala_do_aparelho() {
    assert_eq!(target_pct(1.5, false, true), Some(150));
    assert_eq!(target_pct(1.65, false, true), Some(150)); // zoom do Chrome 110%
    assert_eq!(target_pct(1.25, false, true), Some(125));
    assert_eq!(target_pct(1.0, false, true), None);       // nada a fazer
    assert_eq!(target_pct(1.5, true, true), None);        // celular
    assert_eq!(target_pct(1.5, false, false), None);      // botão desligado
    for d in [0.0, -1.0, f64::NAN, f64::INFINITY] { assert_eq!(target_pct(d, false, true), None); }
    assert_eq!(target_pct(7.0, false, true), Some(500));
}
#[test] fn porcentagem_do_valor_cru_e_limitada() {
    assert_eq!(pct_of(&m1(), 0), 100); assert_eq!(pct_of(&m1(), 2), 150);
    assert_eq!(pct_of(&m2(), -4), 100); assert_eq!(pct_of(&m2(), 0), 150);
    assert_eq!(rel_for(&m1(), 150), 2); assert_eq!(rel_for(&m2(), 150), 0);
    assert_eq!(rel_for(&m1(), 500), 5); // 225%, o máximo dele
}
#[test] fn aplicar_guarda_o_cru_de_antes_e_o_aplicado() {
    let (b, sets) = plan_apply(&[m1(), m2()], None, "S-1", 150);
    assert_eq!(sets, vec![SetRel{id:"m1".into(), rel:2}, SetRel{id:"m2".into(), rel:0}]);
    assert_eq!(b.unwrap(), Before{ sid:"S-1".into(), mons: vec![
        BeforeMon{id:"m1".into(), before_rel:0, applied_rel:2},
        BeforeMon{id:"m2".into(), before_rel:-4, applied_rel:0}]});
}
#[test] fn outro_aparelho_vai_direto_e_o_antes_nao_muda() {
    // aplicado 150; o computador da empresa pede 125
    let (b0, _) = plan_apply(&[m1(), m2()], None, "S-1", 150);
    let agora = [MonScale{cur_rel:2, ..m1()}, MonScale{cur_rel:0, ..m2()}];
    let (b, sets) = plan_apply(&agora, b0.as_ref(), "S-1", 125);
    assert_eq!(sets, vec![SetRel{id:"m1".into(), rel:1}, SetRel{id:"m2".into(), rel:-1}]);
    let b = b.unwrap();
    assert_eq!((b.mons[0].before_rel, b.mons[0].applied_rel), (0, 1));
    assert_eq!((b.mons[1].before_rel, b.mons[1].applied_rel), (-4, -1));
}
#[test] fn nunca_abaixo_da_de_antes() {
    let alto = MonScale{cur_rel:3, ..m1()}; // já 175%
    let (b, sets) = plan_apply(&[alto], None, "S-1", 150);
    assert!(sets.is_empty()); assert_eq!(b, None); // nada tocado, nada a guardar
}
#[test] fn voltar_respeita_mudanca_a_mao_e_pula_monitor_que_sumiu() {
    let b = Before{ sid:"S-1".into(), mons: vec![
        BeforeMon{id:"m1".into(), before_rel:0, applied_rel:2},
        BeforeMon{id:"m2".into(), before_rel:-4, applied_rel:0},
        BeforeMon{id:"m3".into(), before_rel:0, applied_rel:2}]};
    let agora = [MonScale{cur_rel:3, ..m1()} /* dono pôs 175 à mão */, MonScale{cur_rel:0, ..m2()}];
    assert_eq!(plan_restore(&agora, &b), vec![SetRel{id:"m2".into(), rel:-4}]);
}
```

- [ ] **Passo 2:** `cargo test -p remdesk-host-core scale` — falha (módulo não existe).
- [ ] **Passo 3: implementar.** `target_pct`: `None` se `touch || !on` ou `dpr` não finito ou ≤ 0; senão o maior degrau ≤ `round(dpr*100)`; `None` se der 100. `pct_of`: índice `−min_rel + rel` limitado a `[0, STEPS.len()−1]`. `rel_for`: o maior degrau ≤ `pct`, convertido para relativo e limitado a `[min_rel, max_rel]`. `plan_apply`: para cada monitor, `before_rel` = o do arquivo (se houver entrada com o mesmo `id`) senão `cur_rel`; se `target > pct_of(before_rel)` o desejado é `rel_for(target)`, senão `before_rel`; gera `SetRel` quando o desejado ≠ `cur_rel`; o `Before` devolvido mantém as entradas antigas (só `applied_rel` muda), acrescenta monitores novos e é `None` quando nenhum monitor ficaria diferente do seu antes e não havia arquivo. `plan_restore`: para cada entrada com monitor presente, `cur_rel == applied_rel && cur_rel != before_rel` → `SetRel{before_rel}`.
- [ ] **Passo 4:** os testes passam; clippy e fmt limpos.
- [ ] **Passo 5:** commit `feat(escala): regra pura de degraus, alvo, troca e volta`.

### Tarefa 2: o que se quer a cada instante (`Want`)

**Arquivos:** mudar `crates/remdesk-host-core/src/scale.rs`.

**Interfaces (produz):**
```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desired { Keep, Target(u32), Nothing }
pub const PENDING: Duration = Duration::from_secs(15);
pub struct Want { /* estado */ }
impl Want {
    pub fn new() -> Want;
    pub fn login(&mut self, now: Instant);                 // senha certa (sessão nova)
    pub fn request(&mut self, target: Option<u32>, now: Instant); // mensagem da página
    pub fn attached(&mut self);                            // conexão de trabalho abriu
    pub fn detached(&mut self, now: Instant);              // a sessão ficou sem conexão
    pub fn end(&mut self);                                 // encerrar sessão, serviço parando
    pub fn desired(&self, now: Instant) -> Desired;
}
```

- [ ] **Passo 1: testes que falham**
```rust
#[test] fn sem_nada_e_nothing() { assert_eq!(Want::new().desired(t0), Desired::Nothing); }
#[test] fn depois_do_login_espera_15_s_pelo_pedido() {
    let mut w = Want::new(); w.request(Some(150), t0); w.attached();
    w.login(t0 + S(10));                                  // notebook entra de novo com senha
    assert_eq!(w.desired(t0 + S(24)), Desired::Keep);
    w.request(Some(150), t0 + S(12));
    assert_eq!(w.desired(t0 + S(13)), Desired::Target(150));
    let mut v = Want::new(); v.login(t0);
    assert_eq!(v.desired(t0 + S(15)), Desired::Nothing);
}
#[test] fn queda_curta_nao_muda_e_300_s_sem_conexao_volta() {
    let mut w = Want::new(); w.login(t0); w.attached(); w.request(Some(150), t0);
    w.detached(t0 + S(1));
    assert_eq!(w.desired(t0 + S(300)), Desired::Target(150));
    w.attached(); w.detached(t0 + S(400));
    assert_eq!(w.desired(t0 + S(699)), Desired::Target(150));
    assert_eq!(w.desired(t0 + S(700)), Desired::Nothing);
}
#[test] fn celular_assume_e_volta() {
    let mut w = Want::new(); w.login(t0); w.attached(); w.request(Some(150), t0);
    w.login(t0 + S(5)); w.attached(); w.request(None, t0 + S(6));
    assert_eq!(w.desired(t0 + S(6)), Desired::Nothing);
}
#[test] fn encerrar_volta_na_hora() {
    let mut w = Want::new(); w.login(t0); w.attached(); w.request(Some(150), t0);
    w.end(); assert_eq!(w.desired(t0), Desired::Nothing);
}
#[test] fn queda_da_conexao_antiga_depois_do_login_nao_conta() {
    let mut w = Want::new(); w.login(t0); w.attached(); w.request(Some(150), t0);
    w.login(t0 + S(1)); w.detached(t0 + S(2)); // a conexão antiga fecha atrasada
    w.attached(); w.request(Some(150), t0 + S(3));
    assert_eq!(w.desired(t0 + S(400)), Desired::Target(150));
}
```
(`t0 = Instant::now()`, `S = Duration::from_secs`.) Note o 2º teste: `login` não esquece o alvo; durante a espera vale `Keep`.

- [ ] **Passo 2:** roda e falha.
- [ ] **Passo 3: implementar** com o prazo `crate::session::RECONNECT_GRACE`. `detached` só vale depois de um `request` desta sessão (antes disso, durante a espera do login, é ignorado); `attached` zera a contagem.
- [ ] **Passo 4:** passa; clippy e fmt.
- [ ] **Passo 5:** commit `feat(escala): o que se quer a cada instante (login, queda, encerrar)`.

### Tarefa 3: a troca no Windows e o processo na conta do dono

**Arquivos:**
- Criar: `crates/remdesk-host/src/displayscale.rs`
- Mudar: `crates/remdesk-host/Cargo.toml` (feature `Win32_Devices_Display` no `windows`), `crates/remdesk-host/src/main.rs` (`mod displayscale;`, comandos `display-scale` e `diag-scale`), `crates/remdesk-host/src/clipreader.rs` (o lançador vira genérico), `crates/remdesk-host/src/service.rs` (`token_sid`), `crates/remdesk-host/src/userfiles.rs` (`session_token` e `UserToken` passam a `pub(crate)`)

**Interfaces (produz):**
```rust
// displayscale.rs
pub fn list() -> Result<Vec<MonScale>, String>;          // caminhos ativos, como no teste rápido
pub fn set(changes: &[SetRel]) -> Result<(), String>;    // relista e casa pelo id
pub fn command_main(args: &[String]) -> Result<(), String>; // `remdesk display-scale list|set <hex>`
pub fn encode_arg(changes: &[SetRel]) -> String;          // JSON em hexadecimal (um argumento só)
pub fn decode_arg(s: &str) -> Result<Vec<SetRel>, String>;
pub fn diag(seconds: u64) -> Result<(), String>;          // `remdesk diag-scale --seconds S`
// clipreader.rs
pub fn run_as_user(token: HANDLE, args: &[&str], wait: Duration) -> Result<Vec<u8>, String>;
// service.rs
pub(crate) fn token_sid(tok: HANDLE) -> Result<String, String>; // current_user_sid passa a usá-la
```
Saída de `display-scale list`: o JSON de `Vec<MonScale>`. Saída de `display-scale set`: `{"ok":true}` ou `{"ok":false,"error":"…"}`.

Estruturas (`#[repr(C)]`, escritas do zero): cabeçalho `DISPLAYCONFIG_DEVICE_INFO_HEADER` do crate; ler = cabeçalho com `type = DISPLAYCONFIG_DEVICE_INFO_TYPE(-3)` + `min_rel: i32, cur_rel: i32, max_rel: i32`; gravar = `type = -4` + `rel: i32`. Escala na **origem** (`sourceInfo.adapterId`, `sourceInfo.id`); `id` do monitor pelo `DISPLAYCONFIG_TARGET_DEVICE_NAME.monitorDevicePath` do **alvo**; `name` pelo `DISPLAYCONFIG_SOURCE_DEVICE_NAME.viewGdiDeviceName`.

- [ ] **Passo 1: testes que falham** (no próprio arquivo, sem mexer na tela)
```rust
#[test] fn argumento_vai_e_volta() {
    let v = vec![SetRel{id:r"\\?\DISPLAY#WAM2700#5&1&UID#{e6f07b5f}".into(), rel:-4}];
    assert_eq!(decode_arg(&encode_arg(&v)).unwrap(), v);
    assert!(decode_arg("zz").is_err());
}
#[test] fn listar_neste_desktop_devolve_os_dois_monitores() { // só lê
    let l = list().unwrap();
    assert!(l.len() >= 1 && l.iter().all(|m| !m.id.is_empty() && m.min_rel <= m.max_rel));
}
```
e, em `clipreader.rs`, o teste existente `saida_do_leitor_vira_caminhos` continua.
- [ ] **Passo 2:** roda e falha.
- [ ] **Passo 3: implementar.** `run_as_user` recebe os argumentos (o `clip-reader` passa `&["clip-reader"]`, com a mesma espera de 3 s); o processo de escala usa espera de 10 s. `diag`: lista, `plan_apply(…, 150)` sem arquivo, aplica, espera, volta com `plan_restore` (num `Drop`, para voltar mesmo com erro), imprimindo porcentagens antes, durante e depois.
- [ ] **Passo 4:** testes passam. **Com o ok do dono na hora** (troca a escala de verdade por alguns segundos): `remdesk diag-scale --seconds 10` mostra 150% nos dois e volta a 100% / cru −4; depois `remdesk display-scale list` mostra `cur_rel` 0 e −4.
- [ ] **Passo 5:** commit `feat(escala): troca da escala no Windows e o processo display-scale`.

### Tarefa 4: o guardião da escala (`scalekeeper.rs`)

**Arquivos:** criar `crates/remdesk-host/src/scalekeeper.rs` (testes no arquivo, com operações falsas e pasta temporária); `main.rs` ganha `mod scalekeeper;`.

**Interfaces:**
- Consome: Tarefas 1 a 3.
- Produz:
```rust
pub trait ScaleOps: Send + Sync {
    fn user(&self) -> Option<String>;                 // SID da conta na tela; None sem ninguém
    fn list(&self) -> Result<Vec<MonScale>, String>;
    fn set(&self, changes: &[SetRel]) -> Result<(), String>;
}
pub struct DirectOps;      // programa comum e modo dividido: chama displayscale direto; user() = current_user_sid
pub struct OwnerOps;       // serviço: session_token + token_sid; list/set por run_as_user("display-scale", …)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ScaleStatus { pub pct: Option<u32>, pub failed: bool }
pub const FILE: &str = "escala-antes.json";
pub const TICK: Duration = Duration::from_secs(2);
pub const RETRY: Duration = Duration::from_secs(30);
pub struct ScaleKeeper { /* ops, arquivo, Mutex<Want>, aplicado, retry_at, watch::Sender<ScaleStatus>, Notify */ }
impl ScaleKeeper {
    pub fn new(ops: Arc<dyn ScaleOps>, data_dir: &Path) -> Arc<ScaleKeeper>;
    pub fn with_want<R>(&self, f: impl FnOnce(&mut Want) -> R) -> R; // e acorda o laço
    pub fn tick(&self, now: Instant);
    pub fn spawn(self: &Arc<Self>);          // laço: TICK ou acordado por with_want
    pub fn release(&self);                   // end() + volta já, ignorando RETRY
    pub fn status(&self) -> watch::Receiver<ScaleStatus>;
}
```

`tick`: `Keep` → nada. Dentro do `RETRY` depois de uma falha → nada. Lê o arquivo (ilegível → renomeia para `escala-antes.ilegivel.json`, anota no registro, segue sem arquivo). `user()` `None` → nada. **`Target(p)`:** se o arquivo é de outro SID → status `{None, failed:true}`, nada; se já aplicou `p` nesta vida do programa e o arquivo existe → nada; senão `list`, `plan_apply`; **grava o arquivo antes** do `set`; `set`; ok → status `{Some(p), false}` e anota "escala: N% aplicada (M monitores)"; erro → `RETRY`, status `{None, true}`, anota "escala: recusada (…)". **`Nothing`:** sem arquivo → status `{None,false}`; com arquivo de outro SID → nada; senão `list`, `plan_restore`, `set` (vazio também conta como ok), apaga o arquivo, anota "escala: devolvida"; erro → `RETRY`.

- [ ] **Passo 1: testes que falham** (falso que guarda os monitores numa `Mutex` e registra a ordem "gravou arquivo"/"set")
  - `aplica_grava_o_antes_antes_de_trocar`: `request(Some(150))`, `tick` → o arquivo existia quando o `set` foi chamado; monitores em 2 e 0; status `{Some(150), false}`.
  - `volta_e_apaga_o_arquivo`: depois do anterior, `end()`, `tick` → monitores em 0 e −4; arquivo sumiu.
  - `antes_nao_e_regravado_numa_segunda_troca`: aplicar 150, depois `request(Some(125))`, `tick` → `before_rel` continua 0 e −4.
  - `sem_ninguem_na_conta_nada_acontece`: `user()` = `None` → nenhuma chamada a `list`/`set`.
  - `arquivo_de_outra_conta_nao_e_tocado`: arquivo com SID `S-OUTRO` → nem troca nem volta; o arquivo fica.
  - `falha_espera_30_s`: `set` falha → status `failed`; `tick` em +10 s não chama `set`; em +31 s chama.
  - `programa_reiniciado_com_arquivo_volta_sozinho`: arquivo pronto (como depois de uma falha) e `Want::new()` → primeiro `tick` volta e apaga.
  - `arquivo_ilegivel_e_posto_de_lado`: arquivo com `{lixo` → renomeado para `escala-antes.ilegivel.json`; o `tick` seguinte com `Target(150)` aplica normalmente.
  - `monitor_que_sumiu_nao_impede_a_volta`: na volta, `list` só devolve `m1` → `m1` volta e o arquivo é apagado.
  - `release_volta_mesmo_dentro_da_espera`: falha recente + `release()` → `set` chamado.
- [ ] **Passo 2:** falham.
- [ ] **Passo 3:** implementar. `spawn` usa uma thread comum (as operações bloqueiam), acordada por `Notify`/canal ou pelo `TICK`.
- [ ] **Passo 4:** passam; clippy e fmt.
- [ ] **Passo 5:** commit `feat(escala): guardiao da escala com o arquivo do antes`.

### Tarefa 5: ligar ao servidor (mensagens, sessão, "Encerrar sessão")

**Arquivos:** mudar `crates/remdesk-host-core/src/proto.rs`, `crates/remdesk-host-core/src/session.rs`, `crates/remdesk-host-core/src/accesslog.rs`, `crates/remdesk-host/src/server.rs`, `crates/remdesk-host/src/main.rs`, `crates/remdesk-host/src/pipeline.rs` (só se o `FakeDesk` precisar).

**Interfaces:**
- Consome: `ScaleKeeper`, `Want`, `target_pct`.
- Produz:
```rust
// proto.rs
ClientMsg::Scale { dpr: f64, touch: bool, on: bool }      // {"t":"scale","dpr":1.5,"touch":false,"on":true}
ServerMsg::ScaleState { pct: Option<u32>, failed: bool }  // {"t":"scale_state","pct":150,"failed":false}
// session.rs
pub fn end(&mut self, token: &str, dev: &DeviceId) -> bool; // apaga a sessão se o código e o aparelho batem
// accesslog.rs
AccessEvent::Logout { ts: u64, addr: String }              // no resumo, tratado como Disconnect
// server.rs
AppState::new(…, files, scale: Arc<ScaleKeeper>)            // novo último argumento
POST /api/session/end  {"token": "…"} → 204; código que não vale → 401
```
Ligações: login certo → `with_want(login)`; abertura da conexão de trabalho → `with_want(attached)`; fim de `work` → se `sessions.current()` ficou vazio, `with_want(detached)`; `ClientMsg::Scale` → `with_want(request(target_pct(dpr,touch,on)))`; `/api/session/end` → `sessions.end`, `with_want(end)`, `current.send_replace(None)`, registro `Logout`. `work` assina `scale.status()` e manda `ScaleState` ao abrir e a cada mudança. Em `main.rs::serve`: o guardião nasce **antes** de esperar o Tailscale (`OwnerOps` no serviço, `DirectOps` no programa e no modo dividido; pasta de dados), `spawn()`, entra no `AppState`; depois de `until_stopped`, `release()` num `spawn_blocking`, antes de esperar o ajudante sair.

- [ ] **Passo 1: testes que falham**
  - proto: `parse_client(r#"{"t":"scale","dpr":1.5,"touch":false,"on":true}"#)` dá `Scale{1.5,false,true}`; sem `dpr` é erro; `ScaleState{pct:None,failed:true}` vira `{"t":"scale_state","pct":null,"failed":true}`.
  - session: `end` com código certo apaga (o `accepts` seguinte é `false`); com código ou aparelho errado devolve `false` e não apaga.
  - accesslog: `Logout` grava e lê; `summarize` não conta como acesso nem como erro.
  - servidor (com operações falsas do guardião): `escala_aplica_ao_pedir_e_volta_ao_encerrar` (login, conexão, `scale` 1,5 → falso em 150%; chega `scale_state` com `pct:150`; `POST /api/session/end` → 204, a conexão recebe `taken_over`/fecha, o falso volta ao antes, a próxima abertura com o mesmo código é 401); `celular_assumindo_volta_a_escala` (segundo login de outro aparelho manda `touch:true` → volta); `encerrar_sem_codigo_valido_e_401`.
- [ ] **Passo 2:** falham.
- [ ] **Passo 3:** implementar.
- [ ] **Passo 4:** toda a suíte da fase 2 passa; clippy e fmt.
- [ ] **Passo 5:** commit `feat(escala): pedido da pagina, estado da escala e encerrar sessao`.

### Tarefa 6: a página

**Arquivos:** mudar `crates/remdesk-host/assets/index.html` (e o teste de textos `pagina_tem_os_textos_da_secao_7` ou um novo, em `server.rs`, com os quatro textos das restrições globais).

- [ ] **Passo 1:** teste de textos falha (os quatro textos ainda não estão na página).
- [ ] **Passo 2: implementar.**
  - Menu ⋯: `<button role="menuitemcheckbox" id="m-escala">` (escondido quando `tocavel`) e `<button role="menuitem" id="m-encerrar">Encerrar sessão</button>`.
  - Preferência em `localStorage["remdesk.escala"]` (`"off"` = desligada; ausente = ligada).
  - `mandaEscala()`: `enviar({t:"scale", dpr: devicePixelRatio, touch: tocavel, on})`, chamada ao receber `hello` de cada conexão de trabalho, ao mudar o `devicePixelRatio` (`matchMedia("(resolution: Xdppx)")` refeito a cada mudança) e ao tocar no item.
  - `case "scale_state"`: rótulo `Escala do notebook: ligada (N%)` / `Escala do notebook: desligada`; na primeira vez nesta conexão em que `pct` deixa de ser `null`, passa ao "tamanho real" (mesma função dos botões de tamanho); `failed` → `aviso("Não foi possível ajustar a escala do desktop.", true)`, uma vez por conexão.
  - "Encerrar sessão": `POST /api/session/end` com o código guardado (mesmo cabeçalho do `session/check`), e então `voltarParaSenha()` sem tentar reconectar.
- [ ] **Passo 3:** testes passam.
- [ ] **Passo 4: conferir no navegador embutido**, modo de desenvolvimento, senha de teste em pasta temporária, **com o ok do dono na hora** (o modo de desenvolvimento troca a escala de verdade): conectar → os dois monitores a 150% (`remdesk display-scale list`), página em "Tamanho real", rótulo `ligada (150%)`; desligar → volta e rótulo `desligada`; recarregar → continua desligada; religar → aplica; "Encerrar sessão" → volta, tela de senha, `escala-antes.json` sumiu. Simular celular (`resize_window` mobile) → o item não aparece e nada muda.
- [ ] **Passo 5:** commit `feat(escala): pagina pede a escala, botao no menu e encerrar sessao`.

### Tarefa 7: serviço, aceite e registro

- [ ] **Passo 1:** pedir ao dono o "pode reinstalar"; reinstalar pelo comando registrado no `AGENTS.md`.
- [ ] **Passo 2 (riscos do design):** pelo notebook, conectar → o `remdesk.log` (elevado) mostra "escala: 150% aplicada (2 monitores)" (prova o `display-scale` aberto pelo serviço com a conta do dono). Se falhar: parar, registrar e trazer ao dono (alternativa a avaliar: a troca dentro do ajudante se passando pela conta do dono).
- [ ] **Passo 3:** aceites 1 a 7 do design com o dono, um por vez, instrução curta de cada vez. Para o 7, o dono decide se faz (reiniciar o desktop com o ajuste feito); a volta com o desktop bloqueado entra no aceite 3 se o dono bloquear antes de fechar a página.
- [ ] **Passo 4:** atualizar `AGENTS.md` (Estado atual, Próximos passos, Registro de decisões, tabela de fases, "Onde ficam as coisas") e marcar as caixas deste plano. Commit.
- [ ] **Passo 5:** perguntar ao dono antes de avançar o `main` (`git fetch . fase2-controle:main`).
