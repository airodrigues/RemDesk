# Janela de estatísticas — plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** o painel "Diagnóstico" vira a janela "Estatísticas", com os números do desktop (vídeo, fila, arquivos) e dois gráficos do último minuto, só enquanto está aberta.

**Architecture:** a página pede (`stats on/off`). A thread de vídeo (no ajudante, ou no próprio processo no modo de desenvolvimento) passa a contar o segundo e manda `video_stats` dentro dos lotes que já existem (vai à página como texto, pelo caminho de sempre). A escrita da conexão, no serviço, mede o atraso no desktop de cada quadro (escrito − captura, pelo cabeçalho) e soma os bytes de arquivo, e manda `link_stats` uma vez por segundo. A página junta as duas mensagens.

**Tech Stack:** Rust (núcleo `remdesk-host-core`, programa `remdesk-host`), Media Foundation (`ICodecAPI::GetValue`), página `assets/index.html` (JavaScript puro, `canvas`).

**Spec:** `docs/superpowers/specs/2026-12-15-remdesk-estatisticas-design.md`

**Decisão deste plano (dentro do que o design deixa a quem constrói):** em vez de o serviço juntar tudo numa mensagem, vão duas (`video_stats` da thread de vídeo e `link_stats` da conexão) e a página junta. Assim o resumo do ajudante passa pelo caminho de texto que já existe (`FromHelper::Text`) e só o pedido precisa de um tipo novo no canal (`ToHelper::Stats`). O que a página mostra é o mesmo do design.

## Global Constraints

- Testes: `cargo test -p remdesk-host -p remdesk-host-core` (nunca `--workspace`: abre avisos do firewall; se aparecer, Cancelar).
- O registro nunca grava conteúdo nem nomes de arquivos (nomes de ajustes da placa podem).
- Com a janela fechada nada circula: nenhum `video_stats`, nenhum `link_stats`.
- Nada de cópia ou cálculo pesado por quadro no caminho do vídeo; só contadores e um `Instant` em volta da compressão.
- Reinstalar o serviço só com o "pode reinstalar" do dono, na hora.
- Commits por caminho (`git commit -- <arquivos>`), terminando com `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. Janela aberta e reconexão (ou o ajudante recomeçando com época nova): o pedido precisa valer de novo sem o dono fechar e abrir a janela.
2. Tela parada: `video_stats` continua saindo a cada segundo com zeros, e não fica mostrando o último segundo com movimento.
3. Janela fechada: nem a thread de vídeo nem a escrita mandam estatística (teste nos dois lados).
4. Download (desktop → aparelho) também conta como arquivo, não só o envio.
5. Atraso no desktop nunca negativo (relógio do mesmo computador, mas ajuste de horário no meio): satura em 0.

---

### Tarefa 1: mensagens e contador no núcleo

**Files:**
- Create: `crates/remdesk-host-core/src/stats.rs` (e `pub mod stats;` em `lib.rs`)
- Modify: `crates/remdesk-host-core/src/proto.rs`, `crates/remdesk-host-core/src/ipc.rs`

**Interfaces:**
- Produces:
  - `stats::KeyReason` (`Serialize`, `snake_case`): `Conexao, Monitor, Captura, Pagina, Incompleto, Compressor, Intervalo`.
  - `stats::Spread { n: u32, sum_us: u64, max_us: u64 }` com `add(&mut self, us: u64)`, `avg_ms(&self) -> f64` (0 sem amostra), `max_ms(&self) -> f64`, `take(&mut self) -> Spread` (devolve e zera).
  - `ClientMsg::Stats { on: bool }` (`{"t":"stats","on":true}`).
  - `ServerMsg::VideoStats { captured: u32, encoded: u32, skipped: u32, enc_avg_ms: f64, enc_max_ms: f64, kbps: u32, keys: u32, last_key: Option<KeyReason>, gop: Option<u32>, encoder: String, w: u32, h: u32 }` (`"t":"video_stats"`).
  - `ServerMsg::LinkStats { desk_avg_ms: f64, desk_max_ms: f64, up_bytes: u64, down_bytes: u64 }` (`"t":"link_stats"`).
  - `ToHelper::Stats(bool)`, tipo `0x0C`, um byte 0/1 como `Audio`.

- [ ] **Passo 1: testes que falham**
  - `stats::tests::spread_media_pior_e_zera`: `add(1000)`, `add(3000)` → `avg_ms()==2.0`, `max_ms()==3.0`; `take()` devolve esses e o contador fica `n==0`, `avg_ms()==0.0`.
  - `proto::tests::stats_da_pagina`: `parse_client(r#"{"t":"stats","on":true}"#) == Ok(ClientMsg::Stats{on:true})`.
  - `proto::tests::video_stats_em_json`: serializar com `last_key: Some(KeyReason::Monitor)` contém `"t":"video_stats"` e `"last_key":"monitor"`; com `None`, `"last_key":null`.
  - `proto::tests::link_stats_em_json`: contém `"t":"link_stats"` e `"up_bytes":5`.
  - `ipc::tests::stats_ida_e_volta`: `ToHelper::decode(0x0C,&[1])==Ok(ToHelper::Stats(true))`, `&[0]` → `false`, `&[2]` → `Malformed`; `encode` e `decode` de `Stats(true)` batem.
- [ ] **Passo 2:** `cargo test -p remdesk-host-core` — esperado: não compila (tipos novos não existem).
- [ ] **Passo 3:** implementar os tipos acima.
- [ ] **Passo 4:** `cargo test -p remdesk-host-core` — esperado: todos passam. Depois `cargo test -p remdesk-host -p remdesk-host-core`: o programa pode precisar de braços novos nos `match` de `ClientMsg`/`ToHelper` (por ora `ClientMsg::Stats { .. } => {}` e `ToHelper::Stats(_) => {}`, ligados de verdade nas Tarefas 3 e 4).
- [ ] **Passo 5:** commit `feat(estatisticas): mensagens e contador do segundo no núcleo`.

### Tarefa 2: a thread de vídeo conta e manda `video_stats`

**Files:**
- Modify: `crates/remdesk-host/src/pipeline.rs`, `crates/remdesk-host/src/encode.rs`

**Interfaces:**
- Consumes: `KeyReason`, `Spread`, `ServerMsg::VideoStats` (Tarefa 1).
- Produces:
  - `Ctl::Stats(bool)`.
  - `VideoEncoder::info(&self) -> EncoderInfo` com implementação padrão `EncoderInfo::default()`; `pub struct EncoderInfo { pub name: String, pub gop: Option<u32> }` em `encode.rs`.
  - `Video` emite `Out::Text(video_stats)` no máximo uma vez por segundo, só com `Ctl::Stats(true)`.

Como: `want_key: bool` vira `want_key: Option<KeyReason>`, e o compressor novo leva o motivo de quem o derrubou (`restart_encoder(reason)`: `Monitor` no `Select`, `Captura` no `Lost`, `Compressor` no erro do Windows; o primeiro compressor, `Conexao`). `Ctl::Keyframe` → `Pagina`; saída sem quadro completo quando ele era exigido → `Incompleto`. O motivo pedido fica guardado até sair um quadro com `key`; um `key` que ninguém pediu é `Intervalo`. `poll` soma `captured` em `Captured::Frame`; `encode` mede `enc.encode(f)` com `Instant` e soma no `Spread`; `skipped` é a diferença do `slot.skipped()` desde o último resumo. Em `ready`, com o portão aberto, se `stats_on` e passou 1 s desde o último resumo (ou é o primeiro depois de ligar), entra o `video_stats` no lote; `w`/`h` do `config()` (0 sem compressor), `kbps` = `kbps_set`. No `MfEncoder`, depois do segundo `tune`, ler `CODECAPI_AVEncMPVGOPSize` com `GetValue` (`gop`), e registrar uma linha "compressor <nome>: ajustes recusados: <lista>" com os nomes dos `set` que devolveram `false` (lista vazia: "nenhum").

- [ ] **Passo 1: testes que falham** (no `mod tests` de `pipeline.rs`, com o `FakeEncoder`/`setup` que já existem; um ajudante de teste `stats_of(&Batch) -> Option<serde_json::Value>` que acha o `video_stats` no lote):
  - `estatistica_so_com_pedido`: sem `Ctl::Stats(true)`, nenhum lote em 2 s simulados tem `video_stats`; depois de ligar, o próximo lote tem; depois de `Ctl::Stats(false)`, não tem mais.
  - `estatistica_uma_vez_por_segundo`: ligado, lotes a cada 16 ms por 2,5 s simulados têm no máximo 3 `video_stats`, e um deles mostra `captured`/`encoded` > 0.
  - `estatistica_com_tela_parada_zera`: ligado, um quadro e depois 1,5 s sem quadro → o segundo resumo tem `captured == 0` e `encoded == 0`.
  - `motivo_do_quadro_completo`: primeiro `key` → `last_key == "conexao"`; `Ctl::Keyframe` → `"pagina"`; `Ctl::Select(outro)` → `"monitor"`; `Captured::Lost` seguido de quadro → `"captura"`; `key` sem pedido (fazer o `FakeEncoder` devolver `key` com um campo novo `key_always`) → `"intervalo"`.
- [ ] **Passo 2:** `cargo test -p remdesk-host pipeline` — esperado: falham (sem `Ctl::Stats`, sem `video_stats`).
- [ ] **Passo 3:** implementar como descrito.
- [ ] **Passo 4:** `cargo test -p remdesk-host -p remdesk-host-core` — esperado: todos passam, inclusive `pedido_de_quadro_completo_com_a_tela_parada`.
- [ ] **Passo 5:** commit `feat(estatisticas): a thread de video conta o segundo e o motivo do quadro completo`.

### Tarefa 3: o pedido atravessa o serviço e o ajudante

**Files:**
- Modify: `crates/remdesk-host/src/ipc.rs`, `crates/remdesk-host/src/helper.rs`

**Interfaces:**
- Consumes: `Ctl::Stats(bool)` (Tarefa 2), `ToHelper::Stats(bool)` (Tarefa 1).
- Produces: no serviço, `Ctl::Stats(on)` vira `ToHelper::Stats(on)` e o valor é lembrado; depois de cada `ToHelper::Start` (ajudante novo ou época nova) com o valor `true`, manda `ToHelper::Stats(true)` de novo. No ajudante, `ToHelper::Stats(on)` vira `Ctl::Stats(on)` para a thread de vídeo e o valor é lembrado; `start_video` reaplica `Ctl::Stats(true)` na thread nova.

- [ ] **Passo 1: testes que falham**, no estilo de `servico_e_ajudante_levam_video_monitores_e_teclas` e `ajudante_novo_entra_sem_derrubar_a_conexao_e_solta_as_teclas` em `ipc.rs` (serviço e ajudante de verdade, desktop falso):
  - `estatistica_vai_ao_ajudante_e_volta_no_lote`: `Ctl::Stats(true)` na sessão → em até 2 s chega um lote com `video_stats`; sem o pedido, nenhum.
  - `estatistica_continua_com_ajudante_novo`: ligado, um ajudante novo entra (o caso do teste acima) → os lotes do ajudante novo trazem `video_stats` sem novo pedido.
- [ ] **Passo 2:** `cargo test -p remdesk-host ipc` — esperado: falham.
- [ ] **Passo 3:** implementar.
- [ ] **Passo 4:** `cargo test -p remdesk-host -p remdesk-host-core` — esperado: todos passam.
- [ ] **Passo 5:** commit `feat(estatisticas): pedido de estatisticas chega ao ajudante e volta depois de recomecar`.

### Tarefa 4: a conexão mede a fila e os arquivos e manda `link_stats`

**Files:**
- Modify: `crates/remdesk-host/src/server.rs`

**Interfaces:**
- Consumes: `ClientMsg::Stats`, `ServerMsg::LinkStats`, `Spread` (Tarefa 1); `Ctl::Stats` (Tarefa 2).
- Produces:
  - `pub struct Traffic { pub up: AtomicU64, pub down: AtomicU64 }` em `Inner` (`Arc<Traffic>`); `upload` soma o tamanho de cada pedaço recebido em `up`, `download` soma cada pedaço mandado em `down`.
  - `ClientMsg::Stats { on }`: guarda `on` num `Arc<AtomicBool>` partilhado com `write_loop` e manda `Ctl::Stats(on)`.
  - `write_loop` recebe esse `Arc<AtomicBool>` e o `Arc<Traffic>`; para cada `Out::Binary` de vídeo (`v[0] == 1`, cabeçalho de 10 bytes), depois do `put`, soma `now_us().saturating_sub(capture_us)` num `Spread`; um `interval` de 1 s manda, só se ligado, `link_stats` com o `Spread.take()` e as diferenças de `up`/`down` desde o último envio (com a janela fechada, só zera as referências).

- [ ] **Passo 1: testes que falham**, no estilo dos testes da conexão com `FakeDesk` que já existem em `server.rs`:
  - `link_stats_so_com_pedido`: conectado sem pedir, 2,5 s sem `link_stats`; depois de `{"t":"stats","on":true}`, chega um em até 1,5 s, com `desk_avg_ms >= 0`; depois de `on:false`, para.
  - `link_stats_conta_o_envio_de_arquivo`: ligado, um envio de N bytes por `POST /api/files` → a soma de `up_bytes` dos `link_stats` seguintes chega a N.
  - `pedido_de_estatistica_chega_ao_video`: `{"t":"stats","on":true}` faz a sessão do `FakeDesk` receber `Ctl::Stats(true)`.
- [ ] **Passo 2:** `cargo test -p remdesk-host server` — esperado: falham.
- [ ] **Passo 3:** implementar.
- [ ] **Passo 4:** `cargo test -p remdesk-host -p remdesk-host-core` e `cargo clippy -p remdesk-host -p remdesk-host-core` — esperado: todos passam, clippy limpo.
- [ ] **Passo 5:** commit `feat(estatisticas): a conexao mede o atraso no desktop e os arquivos`.

### Tarefa 5: a janela na página

**Files:**
- Modify: `crates/remdesk-host/assets/index.html`

**Interfaces:**
- Consumes: `video_stats` e `link_stats` (Tarefas 2 e 4); o atraso total, o ping e os Mbit/s que a página já calcula.

Como: o item `#m-diag` passa a se chamar "Estatísticas"; ligar manda `{"t":"stats","on":true}`, desligar `on:false`; ao reconectar com a janela aberta, manda de novo depois do `hello`. A janela (o `#diag` de hoje, maior, no mesmo canto, letra menor no celular) mostra, a cada segundo, as linhas do rascunho do design:
- Atraso total (mediana que já existe) com as partes: compressão `enc_avg_ms`, fila `max(0, desk_avg_ms − enc_avg_ms)`, "rede + tela (aprox.)" `max(0, total − desk_avg_ms)`, ping ida e volta.
- Internet recebida (Mbit/s, que já existe) e "pedido" `kbps/1000`.
- Quadros: capturados, comprimidos, descartados (do `video_stats`) e desenhados (o contador que já existe).
- Completos: soma de `keys` no último minuto (histórico de 60), "último há N s" (instante do último `video_stats` com `keys > 0`), o motivo em palavras (conexão, troca de monitor, captura voltou, a página pediu, primeiro não era completo, compressor reiniciado, intervalo normal) e "placa: <gop>" ou "placa: não informado".
- Compressor `encoder` e `w×h`.
- Som, cliques e teclas como hoje.
- Arquivo: "subindo X Mbit/s", "descendo X Mbit/s" (de `up_bytes`/`down_bytes`) ou "nenhum".
- Dois `canvas` pequenos, 60 pontos, desenhados à mão: atraso total e internet; escala do eixo pelo maior valor do minuto.
Sem `video_stats` há mais de 3 s, as linhas do desktop mostram "—".

- [ ] **Passo 1:** conferir no navegador embutido, em modo de desenvolvimento (senha de teste em pasta temporária, apagada depois): abrir a janela, ver os números mudarem com a tela mexendo, zerarem com a tela parada, o motivo "troca de monitor" depois de trocar de monitor, "a página pediu" ao recarregar, o arquivo "subindo" ao mandar um arquivo de teste, e fechar a janela parar as mensagens (aba de rede / contagem no console). Celular simulado: a janela cabe.
- [ ] **Passo 2:** `cargo test -p remdesk-host -p remdesk-host-core` — esperado: todos passam (a página vai embutida no programa).
- [ ] **Passo 3:** commit `feat(estatisticas): janela de estatisticas com graficos na pagina`.

### Tarefa 6: revisão, reinstalação e aceite

- [ ] **Passo 1:** sem revisão independente (mudança média; a regra do dono reserva a revisão para funcionalidade grande).
- [ ] **Passo 2:** `cargo build --release -p remdesk-host` em segundo plano; pedir ao dono o "pode reinstalar"; reinstalar como das outras vezes e conferir o serviço no ar.
- [ ] **Passo 3:** aceite com o dono no notebook, uma instrução por vez: abrir "Estatísticas"; ver o valor da placa; trocar de monitor e ver o motivo; mandar um arquivo grande e ver o atraso e o gráfico durante a passagem; fechar a janela.
- [ ] **Passo 4:** registrar em `docs/fase2-extras.md` (seção nova), `docs/decisoes.md`, `docs/codigo.md`, `docs/SPRINT_ATUAL.md`; erro novo em `docs/ERROS_E_CORRECOES.md` se houver; perguntar ao dono antes de avançar o `main`.
