# RemDesk: som do desktop — plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans (execução nativa, regra do dono). Steps use checkbox (`- [ ]`) syntax.

**Goal:** tocar na página, contínuo e com atraso baixo, o som que sai nos alto-falantes do desktop.

**Architecture:** o ajudante (ou o programa comum) captura o dispositivo de saída padrão em loopback WASAPI, em blocos de 10 ms de PCM 48 kHz estéreo 16 bits, com o instante de captura no relógio comum (`QueryPerformanceCounter`). Os blocos vão por uma mensagem binária nova (tipo 5) na conexão de trabalho, por uma fila própria fora do portão do vídeo, que descarta o mais antigo acima de ~100 ms. A página toca por um `AudioWorklet` com reserva de ~40 ms e alinha com o vídeo pelo instante de captura.

**Tech Stack:** Rust, `windows` 0.101 (feature nova `Win32_Media_Audio`, mesmo pacote; nenhuma biblioteca nova), JavaScript na página.

**Spec:** `docs/superpowers/specs/2026-12-12-remdesk-som-design.md` (aprovado).

## Global Constraints

- PCM 48 000 Hz, 2 canais, 16 bits com sinal, little-endian; blocos de 10 ms (480 quadros = 1920 bytes).
- Mensagem binária tipo 5: cabeçalho de 10 bytes (tipo 5, `capture_us` u64 em 8 bytes, 1 byte reservado = 0) e os bytes PCM.
- Controle `{"t":"audio","on":true|false}`; o desktop só captura com `on:true` da conexão atual.
- Fila de som no desktop: no máximo 10 blocos (~100 ms); acima, descarta o mais antigo.
- Página: reserva alvo ~40 ms; acima de ~150 ms descarta o excesso; botão "Som" desligado ao conectar.
- O registro só anota "som ligado/desligado" e erros, nunca conteúdo.
- Testes da fase 2: `cargo test -p remdesk-host -p remdesk-host-core`.

## Review Focus

1. Dispositivo de saída que muda no meio (fone conectado): a captura se refaz, sem derrubar a conexão.
2. Desktop em silêncio: o loopback não entrega blocos; a página não pode entender isso como queda.
3. Formato do Windows diferente de 48 kHz/16 bits (44,1 kHz, float 32): converte sem chiado.
4. Rede lenta: o som nunca acumula atraso (fila e reserva descartam).
5. Som ligado com troca de aparelho (`taken_over`): a captura para.

---

### Task 1: Captura em loopback e diagnóstico (risco 1, parte do usuário)

**Files:** criar `crates/remdesk-host/src/audio.rs`; mudar `Cargo.toml` (feature `Win32_Media_Audio`), `main.rs` (comando `diag-audio`), `diag.rs`.

**Interfaces:**
- `pub fn to_pcm16_stereo_48k(input: &[u8], fmt: &Fmt) -> Vec<u8>` (pura: float32 ou int16, 1 ou 2+ canais, qualquer taxa → 48 kHz estéreo 16 bits, reamostragem linear).
- `pub struct Fmt { pub rate: u32, pub channels: u16, pub float: bool, pub bits: u16 }`.
- `pub struct Capture` com `fn start() -> Result<Capture, String>` e `fn next_block(&mut self, timeout_ms: u32) -> Result<Option<(u64, Vec<u8>)>, String>` (instante de captura em µs no relógio comum, PCM convertido; `None` em silêncio).
- `remdesk diag-audio --seconds S`: captura S segundos, imprime blocos, bytes e pico (sem gravar som).

- [ ] Teste que falha: `conversao_float_44k_mono_vira_48k_estereo` (tamanho certo e um seno conserva o pico ±1%) e `int16_48k_estereo_passa_igual`.
- [ ] Implementar `to_pcm16_stereo_48k`, `Capture` (IMMDeviceEnumerator → dispositivo padrão de saída → IAudioClient em modo compartilhado com `AUDCLNT_STREAMFLAGS_LOOPBACK` → IAudioCaptureClient) e o diagnóstico.
- [ ] Testes passam; `diag-audio --seconds 5` com um vídeo tocando no desktop mostra blocos e pico > 0. Commit.

### Task 2: Mensagens do som

**Files:** `crates/remdesk-host-core/src/proto.rs`, `crates/remdesk-host-core/src/ipc.rs`.

**Interfaces:** `pub fn audio_frame(capture_us: u64, pcm: &[u8]) -> Vec<u8>`; `ClientMsg::Audio { on: bool }`; `ToHelper::Audio(bool)` (tipo `0x0B`, 1 byte); `FromHelper::Audio { capture_us: u64, pcm: Vec<u8> }` (tipo `0x87`, fora dos lotes do vídeo).

- [ ] Testes que falham: `quadro_de_som_tem_cabecalho_tipo_5`, `audio_on_off_e_lido`, `audio_vai_e_volta_pelo_canal`.
- [ ] Implementar; testes passam; commit.

### Task 3: Captura ligada à conexão

**Files:** `pipeline.rs` (trait `Desk::audio(&self, on: bool) -> Option<AudioRx>`), `helper.rs`, `ipc.rs`, `server.rs`.

**Interfaces:** `pub type AudioRx = tokio::sync::mpsc::Receiver<(u64, Vec<u8>)>`; no programa comum, uma thread de captura; no serviço, o ajudante captura ao receber `ToHelper::Audio(true)` e manda `FromHelper::Audio`; o `RemoteDesk` entrega no `AudioRx`. Na conexão: `audio` on/off liga ou para; a escrita manda os quadros pela fila pequena, com descarte do mais antigo acima de 10; parar ao sair, ao `taken_over` e com `on:false`.

- [ ] Testes que falham (com desktop falso que gera blocos): `som_so_vai_depois_de_ligar`, `som_para_ao_desligar`, `som_nao_acumula_com_rede_lenta` (escrita travada: a fila nunca passa de 10), `som_nao_atrasa_teclas`.
- [ ] Implementar; suíte e clippy limpos; commit.

### Task 4: A página

**Files:** `crates/remdesk-host/assets/index.html`, teste de textos em `server.rs`.

- Botão "Som" na barra (`aria-pressed`), desligado ao conectar; ao ligar, cria o `AudioContext` (no clique) e manda `{"t":"audio","on":true}`.
- `AudioWorklet` (código embutido por `Blob`) com fila de amostras; reserva alvo 40 ms; acima de 150 ms descarta o excesso.
- Sincronia: com o atraso medido do vídeo (instante de captura → desenho) e do som, atrasa o mais adiantado até ficarem a ~40 ms.
- Diagnóstico: linha "Som: N ms de reserva".

- [ ] Teste que falha: o texto "Som" e "Som:" no diagnóstico na lista de textos da página.
- [ ] Implementar; `node --check`; conferir no navegador embutido em modo de desenvolvimento com um som tocando no desktop. Commit.

### Task 5: Aceite

- [x] Pedir "pode reinstalar"; reinstalar e conferir.
- [x] Risco 1 primeiro: com o serviço, ligar o "Som" e tocar um vídeo; se não houver som, ler o registro (com permissão) e, se o ajudante não captar, propor ao dono o processo de captura na conta dele (emenda).
- [x] Os 4 testes de aceite do spec, um por vez.
- [x] Registrar no `AGENTS.md`; perguntar antes de avançar o `main`.
