# RemDesk Fase 2 — Ver a tela e controlar o desktop: plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task (o dono exige execução nativa: o próprio agente implementa, sem subagentes por tarefa). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Um programa no desktop Windows que, por uma página HTTPS aberta pelo Tailscale, mostra a tela e aceita mouse e teclado; primeiro como programa comum, depois como serviço que também mostra a tela de login, a UAC e a tela bloqueada.

**Architecture:** A lógica que não depende do Windows (senha, limite de tentativas, sessão, identidade, posição do mouse, teclas, ritmo de envio, mensagens) fica em uma biblioteca pura, `remdesk-host-core`, testada no PC sem tela. O programa `remdesk` (`remdesk-host`) junta essa lógica com as partes do Windows (captura, compressor da placa, injeção, HTTPS com o certificado do Tailscale) atrás de abstrações. Na etapa 2, o mesmo programa roda como serviço, que guarda a rede e a senha e lança um ajudante dentro da sessão para capturar e injetar.

**Tech Stack:** Rust estável 1.100 (tokio, axum com WebSocket, rustls, argon2, crate `windows`), Media Foundation (compressor H.264 da placa), Desktop Duplication, WebCodecs no navegador, `tailscale.exe` (certificado e identidade), Kotlin (só na etapa 3).

**Spec:** `docs/superpowers/specs/2026-12-10-remdesk-fase2-controle-remoto-design.md` — ler inteiro antes de começar. Ler também o `AGENTS.md` da raiz. As seções citadas neste plano ("seção 8.6") são do design.

---

## Resumo para o dono

**A ordem das coisas:**

1. **Portão 0 (etapa 0 do design):** nove passos de validação, com programas de teste descartáveis. Nenhum código do produto é escrito antes de o portão fechar. Se um risco falhar, a decisão volta para você, como o design prevê.
2. **Etapa 1 (Tarefas 1 a 13):** o programa comum. Você vê a tela e usa mouse e teclado com a conta do Windows já aberta.
3. **Etapa 2 (Tarefas 14 a 18):** o serviço. Tela de login, UAC, tela bloqueada, instalar e desinstalar.
4. **Etapa 3 (Tarefas 19 a 22):** o S22. Só depois de 2026-12-17, 13:35, e do aceite da fase 1. Começa pelo teste do ataque.

**O que você precisa fazer no portão** (eu guio na hora, um passo por vez):

- Ligar os certificados HTTPS no painel do Tailscale e o modo "executar sem supervisão" neste desktop.
- Instalar o Tailscale no notebook, com a mesma conta.
- Estar ao lado do desktop em três testes: monitores dormindo e desligados (G1), tela bloqueada e UAC (G7), digitação nos programas (G6).
- Com o notebook em casa: a prova contra a rede de casa (G4) e o julgamento da nitidez e das teclas (G5).
- Desligar o desktop e ligá-lo pela página do S22 (G8). É o mesmo gesto do aceite 1 da fase 1, que ainda está pendente; os dois são feitos de uma vez.

**Cada ponto em que eu paro e peço sua autorização** (marcado com **[AUTORIZAÇÃO]** no plano):

| Onde | O que eu peço |
|---|---|
| G1 | Apagar os monitores por comando durante 1 minuto (se você preferir, espera o tempo normal do Windows) |
| G2 | Você mesmo liga o HTTPS e o modo "sem supervisão"; eu só confiro, lendo |
| G3 | Regra de firewall temporária: porta 443, só na interface do Tailscale, só para o programa de teste |
| G4 | Captura de pacotes no desktop (`pktmon`, que já vem no Windows) e três ajustes temporários de rede no notebook, com os comandos para desfazer |
| G5 | Servir a tela deste desktop **só para ver**, sem senha, por até 15 minutos, só para aparelhos da sua conta do Tailscale |
| G7 | Instalar e rodar um serviço de teste com a conta do sistema, por 6 minutos; eu entrego o comando de remoção antes |
| G8 | O mesmo serviço de teste iniciando com o Windows, para um único reinício; removido logo depois |
| Tarefa 13 | Regra de firewall do produto (etapa 1) |
| Tarefa 16 | Política do Windows para o botão Ctrl+Alt+Del (só se você quiser o botão) |
| Tarefa 17 | Instalar o serviço do RemDesk |
| Tarefa 22 | Reinstalar o app no S22 |

Nada é instalado no desktop além disso. As bibliotecas novas (seção "Dependências novas") são baixadas pelo Cargo durante a compilação, como na fase 1; nenhuma é GPL ou AGPL.

**Regras que o design não fixa e este plano escolhe.** Confira; qualquer uma pode mudar:

1. **O contador de senhas erradas de um aparelho volta a zero quando a senha certa entra por ele**, e fica só na memória: reiniciar o programa zera. O design diz como o bloqueio cresce, não quando acaba.
2. **Quem foi derrubado por outro aparelho não reconecta sozinho.** Sem isso, as duas páginas ficariam se derrubando.
3. **Porta 443** (o endereço fica sem número de porta). O modo de desenvolvimento usa `127.0.0.1:8770`.
4. **A senha tem no máximo 1024 bytes** (proteção contra travar o programa com uma senha gigante).
5. **A página só é aceita pelo nome exato** (`desktop-air.tail7bce2d.ts.net`), não pelo IP nem pelo nome curto: o certificado só vale para esse nome.
6. **Compressor:** primeiro a interface de vídeo do próprio Windows (Media Foundation), que usa a placa e não pede biblioteca nova. Se não der o atraso baixo, a interface direta da NVIDIA.
7. **Refinamento com a tela parada:** imagem sem perda (PNG). Se ficar grande ou lenta demais no teste, só o pedaço que mudou; em último caso, JPEG de qualidade alta com cor completa.
8. **Números do teste do compressor (R5):** mediana de até 20 ms por quadro e 95% dos quadros em até 40 ms, em 2560×1440. São números do plano, tirados da meta de 80 ms do design.
9. **Onde ficam os arquivos:** etapa 1, em `%LOCALAPPDATA%\RemDesk`; serviço, em `C:\ProgramData\RemDesk` (só o sistema e administradores leem) e o programa em `C:\Program Files\RemDesk`.
10. **Uma revisão independente só, no fim da etapa 2**, antes de juntar ao `main`: é a etapa que roda com poderes de sistema.
11. **Os programas de teste ficam em `prototipos/fase2/`** e são apagados do repositório no fim da etapa 2.
12. **Nos meus testes neste desktop eu uso uma senha de teste aleatória, em pasta separada.** A sua senha eu nunca vejo nem leio.
13. **No teste da UAC, o clique de teste é dado onde você deixar o ponteiro** (em cima de "Não"), e o programa de teste **nunca aperta Enter** no campo de senha.

---

## Global Constraints

- Falar com o dono em português, em linguagem simples. Todo texto visível na página é em português.
- Nenhum código do RustDesk é copiado (AGPL-3.0). Nenhuma dependência GPL ou AGPL. Não declarar licença nos `Cargo.toml`.
- Trabalhar no ramo `fase2-controle`. A pasta é compartilhada: commits só com caminhos exatos (nunca `git add -A`), sem stash, reset ou troca de ramo.
- Dependências Rust: adicionar com `cargo add`, na versão estável que ele escolher; não fixar versão de memória nem usar pré-lançamento.
- **Pedir autorização do dono na hora** antes de: instalar qualquer coisa; criar serviço, regra de firewall ou política do Windows; mudar configuração do Tailscale; rodar programa com a conta do sistema; mexer na rede do notebook. A aprovação do design e deste plano não vale como autorização.
- **O agente nunca desliga, suspende, trava nem reinicia este desktop**, e nunca responde a uma janela de permissão (UAC). Esses passos são do dono.
- **Não tocar no S22 (`com.remdesk.agent`) antes de 2026-12-17, 13:35**, nem pelo `adb`. Usar a página dele para ligar o desktop é uso normal e pode.
- **Nenhum código de produto antes de o Portão 0 fechar** (item G9), salvo decisão do dono.
- O login do dono no Tailscale, o IP `100.111.150.85` e o nome `desktop-air…` não entram no código-fonte nem nos testes: vêm da configuração ou são lidos do Tailscale na hora. Nos testes usar `dono@example.com`, `pc.example.ts.net`, `100.64.0.1` (o desktop) e `100.64.0.7` (um aparelho).
- **A senha do RemDesk do dono nunca passa pelo agente:** o agente não roda `remdesk set-password` na pasta de dados do dono, não lê o arquivo do resumo da senha e não pede a senha no chat.
- O `tailscale funnel` nunca é ligado. O programa nunca escuta em `0.0.0.0` nem no endereço da rede de casa.
- Valores do design, copiados: senha com mínimo de `10` caracteres; bloqueio depois de `5` erros, `60` s, dobrando até `900` s, por aparelho; reconexão sem senha por até `300` s; sinal de vida a cada `1` s; "Sem contato com o desktop." depois de `3` s; refinamento em até `1` s; imagem em até `2` s ao conectar; imagem de volta em até `3` s depois de uma troca de ambiente; atraso mediano de até `80` ms em casa.
- Tempo decorrido sempre com relógio monotônico (`Instant`); hora do sistema só para registrar "quando".
- Ao fim de cada item do portão e de cada tarefa, atualizar o `AGENTS.md` ("Estado atual", "Próximos passos", "Registro de decisões") no mesmo commit. Mensagens de commit em português, com a linha de coautoria do agente.

## Review Focus

Entradas e falhas que o design implica mas não detalha, da mais provável para a menos. Cada uma tem um teste na tarefa dona do código.

1. **O serviço inicia antes de o Tailscale ter endereço** (todo reinício do desktop), ou o certificado ainda não pode ser obtido: o programa espera e tenta de novo; nunca escuta em outro endereço e nunca desiste. → Tarefa 7 (`listen.rs`) e G8.
2. **A página derrubada por outro aparelho tenta reconectar sozinha:** é recusada; as duas páginas não ficam se derrubando. → Tarefa 3.
3. **Tecla presa:** a conexão cai ou a página perde o foco com Ctrl, Alt, Shift ou um botão do mouse apertado; ou um caractere de AltGr chega com Ctrl e Alt ainda apertados no desktop. Tudo é solto. → Tarefa 5.
4. **Os monitores mudam com alguém conectado** (um monitor é desligado, a resolução muda, o monitor escolhido some): o programa manda a lista nova, cai para o principal e não clica fora do lugar. → Tarefa 4.
5. **Senha não definida, arquivo da senha estragado ou senha gigante:** nunca vira "sem senha = entra"; a página diz o que falta. → Tarefa 1 e Tarefa 8.

---

## Estrutura de arquivos

```
Cargo.toml                           (modificar) exclude = ["prototipos"]
prototipos/fase2/                    DESCARTÁVEL — um pacote Cargo próprio, fora do espaço de trabalho
  Cargo.toml
  src/lib.rs                         o que os testes compartilham: captura, compressor, tailscale, tls
  src/bin/proto-video.rs             G1, G5: captura + compressor + página de teste
  src/bin/proto-rede.rs              G3, G4: certificado, escuta no Tailscale, whois
  src/bin/proto-teclas.rs            G6: injeta texto na janela em foco
  src/bin/proto-sistema.rs           G7, G8: serviço mínimo + ajudante com a conta do sistema
  assets/video.html, teclas.html     páginas de teste
  scripts/*.ps1                      instalar/remover o serviço de teste e a regra de firewall
crates/remdesk-host-core/            lógica pura; compila e testa em qualquer sistema
  src/lib.rs
  src/password.rs                    regras e resumo da senha
  src/limiter.rs                     limite de tentativas por aparelho
  src/identity.rs                    resposta do whois e quem pode entrar
  src/origin.rs                      conferência de Host e Origin
  src/session.rs                     sessão, reconexão, uma conexão por vez
  src/geometry.rs                    monitores e conversão de posição do mouse
  src/keys.rs                        tabela de teclas e regra texto/tecla/AltGr
  src/pressed.rs                     o que está apertado; soltar tudo
  src/pacing.rs                      "nada de fila", ajuste de qualidade, tela parada
  src/proto.rs                       mensagens da conexão de trabalho
  src/config.rs                      configuração do programa
  src/accesslog.rs                   registro de acessos e "último acesso"
  src/listen.rs                      decisão de quando e onde escutar; renovação
crates/remdesk-host/                 o programa `remdesk` (só Windows)
  src/main.rs                        subcomandos: run, set-password; etapa 2: install, uninstall, service, helper
  src/tailscale.rs                   chama tailscale.exe: ip, cert, whois
  src/server.rs                      rotas, login, WebSocket, cabeçalhos
  src/capture.rs                     Desktop Duplication + ponteiro
  src/encode.rs                      compressor da placa atrás de `VideoEncoder`
  src/refine.rs                      imagem de refinamento
  src/inject.rs                      SendInput
  src/power.rs                       manter acordado enquanto há conexão
  src/pipeline.rs                    liga captura → compressor → conexão, e entrada → injeção
  assets/index.html                  a página
  (etapa 2) src/service.rs, src/helper.rs, src/ipc.rs, src/desktop.rs, src/sas.rs, src/install.rs
crates/remdesk-agent/, android/      (etapa 3) filtro de acesso, campo "endereço de controle", link "Conectar"
```

## Dependências novas previstas

Para o dono ver. A licença é a que o crates.io informa em 2026-12-10; a versão é a que o `cargo add` escolher.

| Biblioteca | Para quê | Licença |
|---|---|---|
| `windows` | Falar com o Windows: captura, compressor, mouse e teclado, sessões, serviço | MIT ou Apache-2.0 |
| `windows-service` | Esqueleto de serviço do Windows (etapa 2) | MIT ou Apache-2.0 |
| `rustls` | HTTPS | Apache-2.0, ISC ou MIT |
| `ring` | Criptografia usada pelo `rustls` | Apache-2.0 e ISC |
| `axum-server` (ou `tokio-rustls`, MIT ou Apache-2.0) | Servir o `axum` em HTTPS | MIT |
| `tokio-tungstenite` (vem com o recurso `ws` do `axum`) | WebSocket | MIT |
| `argon2` | Resumo lento da senha | MIT ou Apache-2.0 |
| `rand` | Sortear o código da sessão | MIT ou Apache-2.0 |
| `subtle` | Comparar segredos sem vazar tempo | BSD-3-Clause |
| `png` | Imagem de refinamento e desenho do ponteiro | MIT ou Apache-2.0 |
| `jpeg-encoder` (**só se** o PNG não servir, regra 7) | Refinamento em JPEG | (MIT ou Apache-2.0) e IJG |

Sem biblioteca nova: o compressor (Media Foundation faz parte do Windows; o compressor em si faz parte do driver da placa), a captura, o Ctrl+Alt+Del (`sas.dll`, do Windows) e as chamadas ao `tailscale.exe` já instalado. **Se a interface direta da NVIDIA for necessária (regra 6):** o cabeçalho `nvEncodeAPI.h` tem licença MIT e a biblioteca que ele chama já vem com o driver; as declarações são escritas à mão, sem biblioteca nova.

O crates.io só mostra a licença da biblioteca de cima. **A árvore inteira é conferida** no primeiro commit de cada pacote que ganhar dependência (G1 e Tarefas 1, 8 e 14):

```powershell
cargo tree -e normal --format "{l} | {p}" | Sort-Object -Unique | Select-String -Pattern "GPL|AGPL|LGPL|MPL|SSPL|unknown|^ \|"
```

Esperado: nenhuma linha com GPL ou AGPL. Qualquer outra linha que apareça (LGPL, MPL, licença ausente) é mostrada ao dono antes de seguir. Se o primeiro build pedir uma ferramenta que não está instalada (NASM, CMake, LLVM), parar: é ponto de **[AUTORIZAÇÃO]** ou de trocar de biblioteca.

---

## Portão 0 — validar os riscos, antes de qualquer código de produto

É a etapa 0 do design (seção 11). Os itens estão na ordem do que cada um precisa. Cada um diz quem executa, o que conta como "passou" (escrito antes do teste) e o que acontece se falhar. **Resultados são registrados no `AGENTS.md` e nesta lista, com data, no mesmo commit.**

Regras dos programas de teste, que valem para todos os itens:

- Ficam em `prototipos/fase2/`, não viram produto e não são instalados para ficar.
- Só mostram a tela **para ver**; nenhum aceita mouse ou teclado vindos da rede.
- Todo programa de teste encerra sozinho por tempo (o limite está em cada item) e não se reinicia.
- O que roda com a conta do sistema (G7, G8) é copiado antes para `C:\Program Files\RemDeskProto\` (pasta em que só administradores escrevem), segue um roteiro fixo embutido, não obedece a nada vindo de fora e **nunca envia Enter** em campo de senha.
- Esta sessão do agente não tem poderes de administrador (lido em 2026-12-10). Comandos elevados são disparados com `Start-Process -Verb RunAs` depois do "sim" do dono no chat, e **é o dono que clica em "Sim" na janela de permissão**.
- As imagens capturadas ficam fora do repositório (podem mostrar a tela do dono); para o repositório vão só as conclusões.

| Risco | Item | Quem | Precisa de |
|---|---|---|---|
| R5 | G1 | Agente | nada |
| R6 | G1 (agente) e G5 (dono) | Agente; dono | G5 precisa de G2 e G3 |
| R8 | G1 | Dono e agente juntos | nada |
| R7 | G3 (o que funciona) e G4 (a prova contra a rede de casa) | Agente e dono | G2 |
| R9 | G5 | Dono | G2, G3, notebook com Tailscale |
| R10 | G6 | Dono e agente juntos | nada |
| R1, R2 | G7 | Dono e agente juntos | nada |
| R3, R4 | G8 | Dono (desliga e liga) | G2, G3, G7 |
| R11 | **fora do portão** | Dono | etapa 1 pronta (Tarefa 13); o design manda medir com o programa de verdade |

### G1 — Vídeo neste desktop (R5, a parte do agente no R6, R8)

- [x] **G1.1: Criar `prototipos/fase2/`** (pacote próprio) e pôr `exclude = ["prototipos"]` no `Cargo.toml` da raiz. `cargo add windows` com os recursos de Direct3D 11, DXGI e Media Foundation. Conferir a árvore de licenças (comando acima).
  - **Feito em 2026-12-10.** Pacote `remdesk-proto-fase2` em `prototipos/fase2/`, fora do espaço de trabalho. `windows` 0.101.0 (recursos de Direct3D 11, DXGI, Media Foundation, COM, GDI e janelas). Árvore de licenças: tudo "MIT OR Apache-2.0", mais `unicode-ident` com "(MIT OR Apache-2.0) AND Unicode-3.0" (usada só na compilação, pelas macros); nenhuma GPL, AGPL, LGPL ou MPL. O filtro do plano acusa `windows-implement` só porque o nome contém as letras "MPL", e o próprio pacote, que não declara licença de propósito. Nenhuma ferramenta nova foi pedida pelo build.
- [x] **G1.2: `proto-video --monitor <n> --segundos 30 --saida <pasta>`.** Captura com Desktop Duplication, converte para o formato do compressor na própria placa e comprime em H.264 pelo Media Foundation, pedindo compressor de hardware, modo de baixa latência e nenhum quadro B. Grava `video.h264` e `quadros.csv` (número, instante da captura, instante em que o quadro comprimido saiu, bytes, se é quadro completo) e imprime o nome do compressor que o Windows escolheu. Para a tela mudar durante a medição, o protótipo abre um terminal rolando texto sem parar no monitor capturado.
  - **Feito em 2026-12-10.** `prototipos/fase2/src/bin/proto-video.rs` e os módulos `captura`, `conversor`, `compressor`, `janela`, `estat` e `relogio`. O Windows lista um único compressor H.264 de hardware, **"NVIDIA H.264 Encoder MFT"**. Ele aceitou o modo de baixa latência, a taxa constante, a taxa média e a distância entre quadros completos (lidos de volta iguais) e **recusou o ajuste "zero quadros B"** (`0x80070057`); a prova de que não há quadro B é o vídeo gravado (ver G1.3). **Decisões do agente:** a tela é movimentada por uma janela do próprio protótipo, que cobre o monitor com texto de terminal rolando (não um terminal de verdade: posicionar um terminal do Windows 11 em um monitor não é confiável); a janela fica por cima e não rouba o foco. O "instante da captura" é o retorno de `AcquireNextFrame` (fixado antes de medir); o instante em que o Windows apresentou a imagem é gravado à parte, como informação. Taxa pedida: 20.000 kbit/s constante, perfil High; ficam como parâmetros (`--kbps`, `--perfil`).
- [x] **G1.3: Medir o R5** nos dois monitores. O protótipo entrega ao compressor no máximo `60` quadros por segundo (o monitor principal atualiza a 143 Hz; o que chegar entre um e outro é descartado, ficando só o mais recente). **Passa se:** o compressor é o da placa (o nome diz NVIDIA); nada fica retido, isto é, saem tantos quadros quantos entraram e cada um sai sem esperar pela entrada do seguinte; mediana de até `20` ms e 95% dos quadros em até `40` ms entre captura e quadro comprimido, em 2560×1440. **Se falhar:** repetir com a interface direta da NVIDIA (regra 6 do resumo). Se ainda falhar: parar e levar ao dono (seção 6.4 do design).
  - **Feito em 2026-12-10.** **R5 PASSOU nos dois monitores**, com o compressor do Media Foundation (a interface direta da NVIDIA não foi necessária). 30 s cada, até 60 quadros/s, tela inteira rolando texto, todos os quadros contados (sem descartar o começo):

    | Monitor | Quadros | Mediana | 95% em até | 99% em até | Maior |
    |---|---|---|---|---|---|
    | 2560×1440 | 1759 | 6,57 ms | 7,96 ms | 8,91 ms | 10,53 ms |
    | 1920×1200 | 1760 | 4,35 ms | 5,92 ms | 6,61 ms | 9,71 ms |

    Limites do plano: mediana até 20 ms e 95% até 40 ms. **Nada fica retido:** saíram tantos quadros quantos entraram *antes* de mandar o compressor esvaziar (1759 de 1759 e 1760 de 1760); a saída de cada quadro veio antes da entrada do seguinte em todos os casos (0 exceções); o vídeo gravado tem 3 fatias I, 1756 (ou 1757) P e **nenhuma B**. Nenhum quadro foi descartado por o compressor não aceitar entrada. Quase todo o tempo é da compressão (a cópia e a conversão de cor na placa custam 0,3 ms para o programa). Informativo: contando desde o instante em que o Windows apresentou a imagem, a mediana é 10,7 ms e 95% ficam em até 19 ms em 2560×1440 (inclui a espera do limite de 60 quadros/s). O vídeo saiu como H.264 High nível 5.1 (`avc1.640033`) em 2560×1440 e nível 5.0 (`avc1.640032`) em 1920×1200, com SPS e PPS junto de cada quadro completo.
- [x] **G1.4: `proto-video --servir 127.0.0.1:8770`** (página de teste `video.html`, por WebSocket): a página mostra se o navegador aceita o vídeo (`VideoDecoder.isConfigSupported`), descomprime com WebCodecs em um `canvas` e mostra quadros por segundo. Quando a tela para por 300 ms, o protótipo manda a imagem de refinamento (PNG) e registra o tamanho, o tempo para gerar e o resumo SHA-256 dos pixels; a página desenha, calcula o mesmo resumo do `canvas` e mostra. Encerra sozinho em 15 minutos.
    **Feito em 2026-12-10.** A página é `prototipos/fase2/assets/video.html`; o modo é `proto-video --monitor <n> --servir 127.0.0.1:8770`. Ele recusa qualquer endereço que não seja deste computador, confere os cabeçalhos `Host` e `Origin` (outra página aberta no navegador não consegue pedir a tela), só mostra a tela (não aceita mouse nem teclado) e encerra sozinho em no máximo 15 minutos. Enquanto roda, uma janela de teste cobre o monitor escolhido com um texto colorido inventado, em três fases que se repetem: rolando, quase parada (um quadradinho piscando) e parada. Dependências acrescentadas ao protótipo: `axum` 0.8.9 (com WebSocket), `tokio` 1.54.1 e `png` 0.18.1, as três já previstas no plano; o resumo SHA-256 usa o próprio Windows, sem biblioteca nova. Licenças da árvore inteira conferidas de novo: nenhuma GPL, AGPL, LGPL ou MPL. Nenhuma ferramenta nova foi pedida pelo build.
- [x] **G1.5: Medir a parte do agente no R6.** Abrir a página no navegador embutido; se ele não aceitar H.264, usar o Chrome do dono (com o aval dele). **Passa se:** o vídeo aparece e acompanha a tela; com a tela parada, o resumo da página é igual ao do protótipo (pixels idênticos) e o refinamento chega em até `1` s depois de a tela parar. Anotar o tamanho do PNG com uma tela cheia de texto. **Se o PNG passar de 1 s:** aplicar a regra 7 (só o pedaço que mudou; depois JPEG) e medir de novo. **Se o navegador não descomprimir:** trocar o perfil do H.264; se nem assim, parar (seção 6.4).
    **Feito em 2026-12-10, no navegador embutido do Claude (mesmo computador; a rede de verdade é o G5). Resultado da parte do agente no R6: passou no monitor 2 sem ressalva; no monitor principal passou só com uma ressalva que pede decisão (logo abaixo).**

    | Monitor | Vídeo aceito pelo navegador | Quadros/s rolando | Da captura até desenhado: mediana / 95% | Imagens exatas com pixels idênticos | Tamanho do PNG (tela cheia de texto colorido) | Imagem exata desenhada depois de a tela parar | Gerar no desktop (ler + resumo + PNG) |
    |---|---|---|---|---|---|---|---|
    | 2560×1440 (principal, com o cantinho do medidor desconsiderado) | sim (`avc1.640033`) | 58 a 59 | 7,6 ms / 12,6 ms | 5 de 5 (8 de 8 na rodada anterior) | 2,5 MB | 402 a 438 ms | cerca de 6 + 7 + 20 ms |
    | 1920×1200 (monitor 2) | sim (`avc1.640032`) | 58 a 59 | 6,1 ms / 10,7 ms | 5 de 5 (e 14 de 14, 6 de 6 e 46 de 46 nas rodadas anteriores) | 1,5 MB | 361 a 413 ms | cerca de 5 + 4 + 11 ms |

    - **Critérios do plano:** o vídeo aparece e acompanha a tela (nenhum quadro descartado, fila do descompressor sempre em 0); o resumo SHA-256 calculado pela página é igual ao do protótipo em todas as imagens exatas; a imagem exata chega bem antes de 1 s. O navegador aceitou o H.264 nos três modos (`prefer-hardware`, `prefer-software` e sem preferência), então não foi preciso o Chrome do dono nem trocar de perfil. O PNG ficou longe de 1 s: a regra 7 não foi acionada.
    - **Quanto o vídeo sozinho se afasta da imagem exata** (último quadro de vídeo, já assentado, contra a imagem exata): diferença média de 8 a 9 em 255 por cor, mas só 1 a 2 no brilho; de 17% a 50% dos pontos ficam a até 2 de diferença; não há desvio sistemático de cor (média com sinal entre 0 e +0,7). Ou seja: o brilho vem certo e a cor das bordas de texto colorido vem borrada, como o design previa. É a imagem exata que conserta.
    - **RESSALVA, para o dono e para o G9.3: no monitor principal a tela nunca "para".** Há um medidor na barra de tarefas (velocidade da rede, CPU, memória; um retângulo de 206×32 pontos perto do relógio) que se redesenha cerca de 9 vezes por segundo, e o Windows avisa cada redesenho como mudança da tela (os pontos mudam de fato cerca de 1 vez por segundo). Com a regra do design (seção 8.3: "quando a tela para de mudar") **nenhuma imagem exata saiu** em duas rodadas de 75 s e 60 s nesse monitor. Os números do monitor principal na tabela foram medidos com a opção de diagnóstico `--ignorar-caixa 2090,1390,2320,1440`, que desconsidera mudança só dentro desse retângulo. **O produto precisa de uma regra para regiões pequenas que nunca param** (por exemplo: cada quadro de vídeo leva a área que mudou, a página pinta só essa área, e a imagem exata vai para as áreas que pararam). Isso muda o formato das mensagens e não foi construído nem testado: fica para o detalhamento das tarefas (G9.3), com o dono avisado. Um relógio com segundos, um cursor de texto piscando ou um ícone animado teriam o mesmo efeito.
    - **Achados para o produto:**
      1. **Mandar cada quadro assim que sai do compressor.** O protótipo primeiro só olhava a saída na volta seguinte do laço, e a mediana da captura até desenhado era 18 ms (95% em 20 ms a 35 ms); esperando a saída do quadro recém-entregue, caiu para 6 a 8 ms.
      2. **Desligar o agrupamento de pacotes pequenos da conexão (`TCP_NODELAY`).** Sem isso, os quadros pequenos (tela quase parada) atrasavam cerca de 30 ms.
      3. **Pular a imagem exata igual à anterior.** O Windows entrega quadros "novos" com os mesmos pontos (caso confirmado: o medidor da barra de tarefas, que se redesenha cerca de 9 vezes por segundo e muda de fato cerca de 1 vez), e nas primeiras rodadas o protótipo mandou imagens exatas repetidas, com o mesmo resumo da anterior.
      4. **Gerar o PNG fora da thread de captura.** No protótipo a geração (até 35 ms em 2560×1440) segura a captura.
      5. O compressor da placa recusou o ajuste "zero quadros B" (anotado no G1.3); a ausência deles foi provada pelo vídeo.
    - **Cuidados de quem repetir:** nas rodadas do monitor principal a página de teste estava nesse mesmo monitor, escondida atrás da janela de teste; não foi isolado se ela, escondida, provoca quadros "novos" (as imagens exatas saíram mesmo assim, e os quadros avulsos registrados eram só da janela de teste e de um ícone perto do relógio). Na dúvida, deixar a página em outro monitor. A janela de teste precisa de `GdiFlush` depois de cada desenho pequeno, senão o Windows junta vários desenhos e a tela muda poucas vezes por segundo. A lógica da página não tem teste automático.
    - **Não medido aqui:** a rede de verdade, o notebook e a nitidez julgada pelo dono (G5); outro navegador além do embutido (Chrome 156).
    - **Decisão do dono sobre a ressalva (2026-12-10):** ele tira o medidor da barra de tarefas; o produto mantém a regra da tela inteira parada. Aviso registrado: relógio com segundos, cursor de texto piscando e ícones animados têm o mesmo efeito; se o texto ficar borrado com a tela parada no G5, a regra por região volta à mesa no G9.3.
- [ ] **G1.6: R8, com o dono ao lado.** O protótipo roda por 4 minutos com uma janelinha sempre visível que troca um número a cada 500 ms (sem isso, tela apagada e tela sem mudança dariam o mesmo resultado) e registra cada quadro e cada erro da captura. **[AUTORIZAÇÃO]** para apagar os monitores por comando (ou o dono espera o tempo normal do Windows). Duas rodadas de 1 minuto: (a) monitores dormindo, do jeito que ficam quando o dono está fora; aos 30 s o protótipo pede ao Windows tela ligada e injeta um movimento de mouse de 1 ponto, para ver se a tela acorda sozinha; (b) monitores desligados no botão. **Passa se**, nas duas, os quadros continuam chegando na resolução do monitor, com intervalo de até `3` s (contando o tempo de refazer a captura). **Se falhar em (b) e passar em (a):** registrar "dormindo sim, desligado no botão não"; é como o dono já usa. **Se falhar em (a):** levar ao dono as saídas da seção 11 (adaptador que simula monitor, ou os monitores virtuais já instalados).
    **Feito em parte em 2026-12-10. O dono autorizou apagar os monitores por comando (respondeu "Sim, pode apagar"), mas estava fora de casa: ninguém estava ao lado do desktop. Resultado do R8: FALHOU em (a) pelo critério do plano, mas o próprio teste mostrou uma saída; (b) NÃO FOI FEITO. A escolha da saída de (a) é do dono.**

    O modo é `proto-video --r8`: captura os dois monitores ao mesmo tempo, cada um seguido pelo nome que o Windows dá, com uma janelinha em cada um trocando um número a cada 500 ms; grava cada quadro, cada erro e cada aviso do Windows de tela ligada ou apagada. Rodada única de 4 minutos e meio (`--segundos 270 --apagar-aos 60 --acordar-aos 90 --bipes 55:1,120:2,140:3,200:4`), com bipes avisando o dono de cada etapa.

    | Etapa | O que aconteceu | Monitor principal | Monitor 2 |
    |---|---|---|---|
    | 0 a 60 s, telas ligadas | quadros chegando | sim | sim |
    | 60 s: o programa apaga os monitores por comando | o Windows avisou "tela apagada" 0,2 s depois | — | — |
    | 60 a 90 s, **monitores dormindo** (a) | **nenhum quadro em 30,3 s**; a captura não deu erro, só não entregou nada | 0 quadros | 0 quadros |
    | 90 s: o programa pede tela ligada ao Windows e move o mouse 1 ponto | o Windows avisou "tela ligada" **0,34 s depois** e os quadros voltaram na hora, na mesma resolução, sem ninguém tocar em nada | voltou | voltou |
    | 140 a 200 s, reservado para os monitores desligados no botão (b) | **ninguém desligou** (o dono estava fora de casa); os quadros continuaram, como esperado com os monitores ligados | maior intervalo 0,13 s | maior intervalo 0,05 s |

    - **(a) Dormindo: falhou no critério** (o limite era 3 s entre quadros; foram 30,3 s sem nenhum). Com os monitores dormindo o Windows não desenha a tela, então não há o que capturar. É o estado em que o dono deixa os monitores quando sai.
    - **A saída que o teste mostrou:** o próprio programa acorda a tela em 0,34 s. Foram dois pedidos juntos (dizer ao Windows que a tela é necessária, e um movimento de mouse de 1 ponto); **não foi isolado qual dos dois acorda**. Se o produto fizer isso quando alguém conecta, a captura funciona; o efeito é que os monitores de casa acendem enquanto o dono usa de longe (o design já aceita que eles mostrem tudo, seção 7).
    - **Decisão do dono (2026-12-10): o RemDesk acorda a tela quando alguém conecta** (os monitores de casa acendem durante o uso de longe), em vez de um adaptador que simula monitor ou dos monitores virtuais. Entra no G9.3; a técnica ainda precisa ser provada a partir do serviço e na tela de login (G7 e G8).
    - **(b) Desligados no botão: não foi feito.** O dono estava fora de casa e confirmou que não desligou os monitores. **R8 (b): sem resposta.** O dono disse que, quando está fora, os monitores ficam dormindo e não são desligados no botão (seção 3 do design), então (b) só importa se esse hábito mudar. Para repetir com alguém em casa: a mesma linha de comando acima.
    - **Não testado aqui:** acordar a tela a partir de um serviço, na tela de login ou com a tela bloqueada (itens G7 e G8); monitores que dormiram pelo tempo normal do Windows em vez de por comando (o aviso do Windows foi o mesmo, "tela apagada"); ligar o desktop já com os monitores dormindo (parte do R3).
- [x] **G1.7: Registrar e commitar** (`prototipos/fase2/…`, `Cargo.toml`, `AGENTS.md`, este plano).
    **Feito em 2026-12-10.** Commits `7f95a16` (G1.1 a G1.3), `b30cdd2` (G1.4 e G1.5), `890b094`, `334fa47` e `60f8822` (registro e G1.6) e a correção do G1.6 (b).

### G2 — Pré-requisitos do dono no Tailscale

O agente guia, o dono faz, o agente confere só lendo.

- [x] **G2.1: Certificados HTTPS.** Antes, conferir na documentação atual do Tailscale ("Enabling HTTPS") onde fica a chave. Em 2026-12-10 o caminho conhecido é: painel de administração (`login.tailscale.com/admin`), página **DNS**, seção **HTTPS Certificates**, botão **Enable HTTPS**. Lembrar o dono do que ele já aceitou: o nome `desktop-air.tail7bce2d.ts.net` entra em uma lista pública de certificados. **Conferência (só leitura):**
  ```powershell
  (& "C:\Program Files\Tailscale\tailscale.exe" status --json | ConvertFrom-Json).CertDomains
  ```
  Esperado: aparece `desktop-air.tail7bce2d.ts.net`. Em 2026-12-10 a lista veio vazia.
  **Em 2026-12-10 (G2):** documentação conferida (`tailscale.com/docs/how-to/set-up-https-certificates`): o caminho é o mesmo. Detalhe a mais: ligar o HTTPS não publica nada sozinho; o nome só entra na lista pública quando se pede o certificado da máquina (`tailscale cert`, G3). **Feito em 2026-12-10:** o dono ligou pelo painel, no navegador do S25, fora de casa; a conferência deste desktop mostrou `desktop-air.tail7bce2d.ts.net` em `CertDomains`.
- [x] **G2.2: Modo "executar sem supervisão".** O dono clica no ícone do Tailscale perto do relógio, **Preferences**, **Run unattended**, e confirma o aviso. Alternativa, se o menu não tiver a opção: o dono roda `tailscale set --unattended` (a opção existe na versão 1.106.4 instalada; lido na ajuda do comando). **Conferência (só leitura):**
  ```powershell
  & "C:\Program Files\Tailscale\tailscale.exe" debug prefs | Select-String "ForceDaemon"
  ```
  Esperado: `"ForceDaemon": true`. Em 2026-12-10 a linha não existia. Isso só é provado de verdade no G8.
  **Feito em 2026-12-10:** o dono estava fora de casa e autorizou o agente a ligar pelo comando; o agente rodou `tailscale set --unattended` (código 0, sem pedir permissão de administrador). A conferência mostrou `"ForceDaemon": true`, o Tailscale continuou conectado e o serviço `Tailscale` está com início automático. Documentação conferida no mesmo dia (`tailscale.com/docs/how-to/run-unattended`): o menu é o mesmo do plano.
- [x] **G2.3: Tailscale no notebook**, com a mesma conta, e Chrome ou Edge. **Conferência:** `tailscale status` neste desktop lista o notebook; `tailscale ping <nome do notebook>` responde. Anotar o nome e o endereço dele.
  **Feito em 2026-12-10, à noite, pelo dono:** o notebook entrou como **`msi`**, `100.93.51.60` (identificador estável `nyKQNSozz621CNTRL`, sem tags); `tailscale ping msi` respondeu em 4 ms, direto pela rede de casa (`192.168.31.145:41641`). Navegador: Chrome. Adaptador de rede `Wi-Fi` (Intel Wi-Fi 6E AX211), IP de casa por DHCP `192.168.31.145`.
- [x] **G2.4: Perguntar ao dono, sem travar o portão:** a conta `admin` do Windows (é dele? tem senha? pode ser desativada?) o tempo de suspensão por ociosidade; e a expiração da chave deste desktop no Tailscale (2027-06-07), que ele pode desativar no painel. Registrar as respostas.
  **Lido em 2026-12-10, sem mudar nada:** plano de energia "Desempenho Máximo"; na tomada, o Windows nunca suspende e nunca apaga a tela por ociosidade. Conta `admin`: ativa, sem senha, último uso em 26/06/2026 (falta o dono dizer se é dele e se pode ser desativada). Expiração da chave do desktop: continua (o dono pode desligar no painel, página Machines). **Resposta do dono, 2026-12-10:** a conta `admin` é dele e pode ser desativada; o agente tentou (`Disable-LocalUser -Name admin`) e recebeu "Acesso negado" (sessão sem poderes de administrador); fica com o dono, num PowerShell de administrador. A `airod` também é administradora. **Resolvido em 2026-12-10, à noite:** o dono **apagou** a conta `admin` (em vez de desativar) ao chegar em casa; conferido só lendo: `Get-LocalUser` não a encontra, e o grupo de administradores (SID `S-1-5-32-544`) tem só `airod` e o `Administrator` embutido, que está desativado.

### G3 — Certificado, escuta e identidade (R7, a parte que tem de funcionar)

- [x] **G3.1: `proto-rede`.** Lê o endereço do desktop no Tailscale (`tailscale ip -4`) e o nome (`tailscale status --json`); pede o certificado (`tailscale cert --cert-file … --key-file … <nome>`, que pode levar até 1 minuto na primeira vez) para uma pasta em `%LOCALAPPDATA%\RemDeskProto\`; escuta **só** em `<endereço do Tailscale>:443`; registra em arquivo **toda conexão aceita, antes do HTTPS** (hora e endereço de quem chegou); para cada pedido roda `tailscale whois --json <ip:porta>` e responde uma página com o login e o nome do aparelho. Encerra sozinho em 30 minutos.
    **Feito em 2026-12-10.** O programa é `prototipos/fase2/src/bin/proto-rede.rs` (`proto-rede [--porta 443] [--minutos 30] [--saida <pasta>]`), no mesmo pacote do G1 (commit `c27175f`). Bibliotecas novas: `rustls` 0.23.48 só com o `ring` (sem os recursos padrão), `tokio-rustls` 0.26.6 e `serde_json` 1; o `ring` compilou sem pedir CMake nem NASM, e o `aws-lc` (que pediria) não está na árvore. Licenças conferidas: nenhuma GPL, AGPL, LGPL ou MPL. O certificado veio em **36 s, sem pedir permissão de administrador**, e foi para `%LOCALAPPDATA%\RemDeskProto\` (fora do repositório; a chave nunca foi mostrada). O arquivo traz 4 certificados na cadeia; emissor Let's Encrypt (intermediário `YE1`); **válido de 2026-12-10 19:22 a 2027-03-10 19:22** (90 dias). O programa só pede o certificado se os arquivos não existem, para não esbarrar no limite da Let's Encrypt. Aviso para o produto: no `rustls` atual o fornecedor `ring` está marcado como obsoleto porque não tem troca de chaves pós-quântica; o fornecedor padrão (`aws-lc-rs`) pediria CMake e NASM, o que é ponto de autorização. Fica para a Tarefa 2 decidir.
- [x] **G3.2: [AUTORIZAÇÃO] Regra de firewall temporária.** *(não foi preciso; ver a nota)* Texto a pedir: "Criar uma regra de firewall temporária que libera a porta 443, só na interface do Tailscale, só para o programa de teste?" Depois do sim (elevado; o dono clica na janela de permissão):
  ```powershell
  New-NetFirewallRule -DisplayName "RemDesk prototipo (temporaria)" -Direction Inbound -Action Allow -Protocol TCP -LocalPort 443 -InterfaceAlias "Tailscale" -Program "<caminho do proto-rede.exe>"
  ```
  Para remover: `Remove-NetFirewallRule -DisplayName "RemDesk prototipo (temporaria)"`. Se o Windows mostrar a pergunta "permitir que este aplicativo se comunique", a resposta é do dono e a recomendada é **Cancelar** (a regra acima já basta; a pergunta criaria uma regra larga demais).
    **Não foi preciso, em 2026-12-10 (decisão do agente; o dono ainda não conferiu).** Lido antes de testar: o próprio Tailscale já criou neste desktop duas regras `Tailscale-In` que liberam **qualquer** entrada (qualquer protocolo, porta e programa) endereçada aos IPs deste desktop no Tailscale (`100.111.150.85` e o IPv6), nos perfis Privado e de Domínio; o adaptador do Tailscale é Privado. Nenhuma regra foi criada, e o Windows não perguntou nada (nenhuma regra citando o `proto-rede.exe` apareceu). O G3.4 provou que o S25 chega. **Consequências:** (1) a Tarefa 13 (regra de firewall do produto) e o "preço" da seção 6.5 do design ("uma regra de firewall") podem não ser necessários; (2) qualquer programa deste desktop que escute no IP do Tailscale fica alcançável por todos os aparelhos da rede do Tailscale; (3) hipótese para o G4, **não testada**: a regra só vale nos perfis Privado e de Domínio, e a rede com fio é Pública.
- [x] **G3.3: Conferir daqui.** `Get-NetTCPConnection -LocalPort 443 -State Listen` mostra só o endereço do Tailscale. `curl.exe -m 5 https://192.168.31.200/` e `curl.exe -m 5 https://127.0.0.1/` não conectam. `curl.exe https://<nome>/` (do próprio desktop) abre sem erro de certificado; anotar o que o whois diz do próprio desktop (em 2026-12-10 ele respondia; o produto recusa essa origem na Tarefa 2).
    **Feito em 2026-12-10.** Escutando só em `100.111.150.85:443` (processo `proto-rede`). `https://192.168.31.200/` e `https://127.0.0.1/`: conexão recusada (código 7 do `curl`). `https://desktop-air.tail7bce2d.ts.net/` do próprio desktop: 200, certificado verificado. O whois do próprio desktop respondeu normalmente (o próprio desktop, sem tags), como em 2026-12-10; o produto recusa essa origem pelo endereço (Tarefa 2).
- [x] **G3.4: (dono) Abrir `https://desktop-air.tail7bce2d.ts.net/` no S25 Ultra**, no 4G/5G. **Passa se:** o cadeado aparece sem aviso; a página mostra o login do dono e o nome do S25; o registro mostra a conexão vinda de `100.99.115.48`. Anotar a validade do certificado.
    **Passou em 2026-12-10, às 20:21.** O dono, na rua, pelo 4G/5G, ligou o Tailscale do S25 e abriu o endereço no Chrome; mandou a captura da tela. A página abriu sem aviso (o Chrome do Android não mostra mais um cadeado: mostra um ícone de ajustes no lugar) e trouxe o login dele e o aparelho `s25-ultra-de-alexandre`, sem tags. O registro do desktop mostrou três conexões aceitas vindas de `100.99.115.48` (a página, o ícone da página e uma recarga), todas com HTTPS sem erro e o nome pedido certo. Validade do certificado: até 2027-03-10.
- [x] **G3.5: Registrar e commitar. Se falhar** o certificado, a escuta ou a identidade: a alternativa é o `tailscale serve` na frente (seção 6.5), com os limites dele; **a decisão volta ao dono** e as Tarefas 2, 7 e 8 são replanejadas.
    **Feito em 2026-12-10. R7, a parte que tem de funcionar: passou** (certificado, escuta só no Tailscale e identidade). A parte que tem de falhar é o G4, que precisa do notebook em casa.

### G4 — A prova contra a rede de casa (R7, a parte que tem de falhar)

Com o `proto-rede` no ar e o notebook **no Wi-Fi de casa, com o Tailscale desligado**. O agente guia; o dono roda os comandos em um PowerShell de administrador do notebook.

- [x] **G4.1: [AUTORIZAÇÃO]** para (1) capturar pacotes neste desktop com o `pktmon` do Windows, elevado, só na porta 443, e (2) três ajustes temporários de rede no notebook: uma rota, um endereço a mais no Wi-Fi e a remoção dos dois. Antes de começar, entregar ao dono os comandos de desfazer do item G4.6.
    **Autorizado pelo dono em 2026-12-10, às 22:30** ("Sim, autorizo"), depois de receber os comandos de desfazer. Uma segunda autorização, às 23:56, cobriu a opção `dhcpstaticipcoexistence` do notebook e uma segunda captura (ver G4.4). O dono clicou nas duas janelas de permissão do Windows.
- [x] **G4.2: Controle** (sem ele, "não conectou" pode ser só um teste malfeito). No notebook, `ping 192.168.31.200` responde. No desktop, o `pktmon` fica contando pacotes para a porta 443 (conferir a sintaxe com `pktmon help` na hora; ao fim, `pktmon stop` e `pktmon filter remove`). Nos itens G4.3 e G4.4, o controle vale se a captura mostrar os pacotes do notebook **chegando pela placa de rede com fio**.
    **Feito em 2026-12-10.** Três controles: (1) **o programa escutava**: com o Tailscale do notebook ainda ligado, o dono abriu `https://desktop-air.tail7bce2d.ts.net/` no Chrome do notebook às 22:36:59 e a página mostrou o login dele e o aparelho `msi`; a escuta (`Get-NetTCPConnection`) foi conferida de novo antes e depois de cada tentativa; (2) **o notebook alcançava o desktop pela rede de casa**: `ping 192.168.31.200` respondeu nas duas rodadas; (3) **a captura via os pacotes**: a primeira rodada registrou as visitas do controle 1 pela placa do Tailscale (30 pacotes em cada sentido), e as tentativas chegaram pela placa com fio (G4.3 e G4.4). A captura foi feita por um script elevado fora do repositório (`pktmon filter add G4 -t TCP -i 100.111.150.85 -p 443`; `pktmon start --capture --comp all --type all --pkt-size 0`; parada por um arquivo-sinal; `etl2txt`; `filter remove`), uma janela de permissão por rodada. Filtrar só pela porta 443 não serve: o desktop tem muito tráfego HTTPS de saída. **Os relógios diferem:** o do desktop estava cerca de 15 s atrás do do notebook.
- [x] **G4.3: Prova (a): passar pelo endereço de casa.** No notebook:
  ```powershell
  route add 100.111.150.85 mask 255.255.255.255 192.168.31.200
  ```
  ```powershell
  curl.exe -vk --connect-timeout 5 https://100.111.150.85/
  ```
  **Passa se:** o `curl` não conecta **e** o registro do `proto-rede` não tem conexão aceita **e** a captura mostra que os pacotes chegaram (controle).
    **PASSOU em 2026-12-10, às 22:43** (Tailscale do notebook desligado; `Find-NetRoute` mostrou saída pelo `Wi-Fi` com próximo salto `192.168.31.200`). O `curl` esgotou o tempo (5 s); o registro do `proto-rede` não tem conexão nova. **A captura mostra o pedido (SYN) e duas repetições chegando pela placa com fio** (Realtek, vindos do MAC do Wi-Fi do notebook, `192.168.31.145` → `100.111.150.85:443`), passando por todos os filtros da placa (Kaspersky, Zscaler e outros) e **descartados pelo TCP/IP do Windows com o motivo `Not locally destined`**. Nenhum pacote saiu de volta (0 enviados em todas as placas).
- [x] **G4.4: Prova (b): o mesmo, usando como seu o endereço do S25 no Tailscale.** No notebook (conferir antes o nome do adaptador com `Get-NetAdapter`):
  ```powershell
  netsh interface ipv4 set interface "Wi-Fi" dhcpstaticipcoexistence=enabled
  ```
  ```powershell
  netsh interface ipv4 add address "Wi-Fi" 100.99.115.48 255.255.255.255
  ```
  **Atenção (achado em 2026-12-10):** sem a opção `dhcpstaticipcoexistence=enabled`, o `add address` **desliga o DHCP do Wi-Fi e tira o IP de casa**; o `curl` então falha no próprio notebook (`bind failed with errno 10049`, código 45) sem mandar pacote nenhum. Antes do `curl`, conferir com `Get-NetIPAddress -InterfaceAlias "Wi-Fi"` os dois endereços como `Preferred` e o DHCP `Enabled`, e confirmar que o Tailscale do notebook continua desligado (ele pode religar sozinho quando a rede volta).
  ```powershell
  curl.exe -vk --interface 100.99.115.48 --connect-timeout 5 https://100.111.150.85/
  ```
  **Passa** pelos mesmos três critérios.
    **PASSOU em 2026-12-10, às 23:59 e às 00:00 (já 2026-12-11)**, na segunda rodada. A primeira tentativa, às 22:47, **não valeu** (o `add address` desligou o DHCP; ver a atenção acima); o Wi-Fi foi restaurado com `netsh interface ipv4 set address "Wi-Fi" dhcp` antes de repetir. Na segunda rodada, as duas tentativas com `--interface 100.99.115.48` esgotaram o tempo; o registro do `proto-rede` (no ar das 23:57 às 00:01) não tem conexão nenhuma. **A captura mostra os dois pedidos com origem `100.99.115.48`, cada um com duas repetições (6 pacotes), chegando pela placa com fio e descartados pelo TCP/IP com `Not locally destined`**; nenhuma resposta saiu, nem pela placa com fio nem pelo túnel. Detalhe: na tentativa das 23:59 o Tailscale do notebook tinha religado sozinho e o `Find-NetRoute` apontava para ele, mas o pedido, preso ao endereço do Wi-Fi, saiu mesmo assim pela rede de casa (a captura prova); a das 00:00 foi feita com o Tailscale do notebook desligado de novo e o `Find-NetRoute` mostrando `Wi-Fi` e `192.168.31.200`.
- [x] **G4.5: Anotar o que barrou** (a captura diz se o pacote foi descartado na entrada ou se a resposta saiu pelo túnel). Lido em 2026-12-10: este Windows não aceita, em uma placa, pacote endereçado ao IP de outra (`WeakHostReceive` desligado em todas); a prova confirma ou desmente.
    **Confirmado em 2026-12-10:** nas duas provas o pacote foi **descartado na entrada** pelo TCP/IP do Windows (`DropReason Not locally destined`), antes do firewall e antes do programa; nenhuma resposta saiu. É o modelo de "host forte" do Windows (`WeakHostReceive` desligado). A regra `Tailscale-In` (perfis Privado e de Domínio; a rede com fio é Pública) nem chegou a ser consultada. **Consequência para o produto:** a barreira 1 depende de `WeakHostReceive` continuar desligado na placa com fio; vale a Tarefa 8 conferir isso ao iniciar e recusar escutar (ou avisar) se estiver ligado.
- [x] **G4.6: Desfazer no notebook e conferir:**
  ```powershell
  netsh interface ipv4 delete address "Wi-Fi" 100.99.115.48
  ```
  ```powershell
  netsh interface ipv4 set interface "Wi-Fi" dhcpstaticipcoexistence=disabled
  ```
  ```powershell
  route delete 100.111.150.85
  ```
  `route print` e `ipconfig` sem sobras; DHCP do Wi-Fi `Enabled`; religar o Tailscale do notebook. No desktop, parar a captura. (Se o DHCP tiver sido desligado por engano: `netsh interface ipv4 set address "Wi-Fi" dhcp`.)
    **Feito em 2026-12-11, às 00:03.** O Wi-Fi do notebook ficou só com `192.168.31.145` (DHCP), DHCP `Enabled`, `dhcpstaticipcoexistence` desligada (o comando respondeu "Ok."; a leitura de volta falhou por erro de digitação no comando de conferência e não foi repetida), rota apagada, ping ao desktop respondendo, Tailscale religado (`tailscale ping msi` em 5 ms). No desktop, as duas capturas pararam pelo arquivo-sinal e o script removeu o filtro; o `proto-rede` foi encerrado. Os arquivos das capturas ficaram fora do repositório, na pasta temporária da sessão.
- [x] **G4.7: Registrar e commitar. Se (a) ou (b) conectar:** a barreira 1 do design precisa de outro meio. **Parar tudo**: nada do produto é construído até o dono decidir (seção 11).
    **Feito em 2026-12-11. R7, a parte que tem de falhar: PASSOU** (nenhuma das duas provas conectou, e a captura prova que os pacotes chegaram e foram descartados na entrada). Com o G3, **o R7 passou inteiro**.

### G5 — Nitidez e teclas no notebook (a parte do dono no R6, e o R9)

- [x] **G5.1: [AUTORIZAÇÃO]** Texto a pedir: "Servir a tela deste desktop, só para ver, sem senha, por até 15 minutos, só para aparelhos da sua conta do Tailscale?" O `proto-video --servir-tailscale` usa a escuta, o certificado e o whois do G3, **recusa quem não tiver o login do dono**, não aceita entrada nenhuma e encerra em 15 minutos. Ajustar a regra de firewall temporária para este programa.
    **Autorizado pelo dono em 2026-12-11, 00:13 ("Sim, autorizo"), com o dono em casa, no notebook.** Construído em `src/tailscale.rs` (preparo: IP e nome pelo `tailscale`, certificado do G3, `rustls` com `ring`; e um ouvinte próprio para o `axum` que, a cada conexão, pergunta ao `tailscale whois` quem chegou e fecha a conexão antes do HTTPS se o login não for o do dono). Rotas: `/` (vídeo), `/ws`, `/teclas` e `/teclas/ws` (só registra; nada é injetado). **Nenhuma regra de firewall foi criada:** as `Tailscale-In` do próprio Tailscale bastaram, como no G3. Rodadas: monitor principal de 00:14 a 00:29 (texto de teste, sem visita do notebook: ele só abriu depois de o programa encerrar), de 00:32 a 00:40 (texto de teste) e de 00:40 a 00:53 com a tela de verdade (`--sem-janela`), parado pelo agente a pedido do dono. Todas as conexões aceitas tinham o login do dono (do `msi` e, no ensaio, do próprio desktop); nenhuma recusa apareceu porque nenhum outro login tentou.
- [x] **G5.2: (dono) R6 no notebook**, no Chrome ou no Edge, em casa: olhar a tela parada e rolando um texto, em "ajustado à janela" e em "tamanho real", nos dois monitores. ~~A tela do notebook é 1920×1080~~ (corrigido pelo dono no teste: é **2560×1600**, com escala do Windows em 150%; placa NVIDIA GeForce RTX 5080 Laptop). **O critério é o julgamento do dono**; anotar as palavras dele e o que a página mostra (se o notebook aceita o vídeo e se usa a placa dele para descomprimir). **Se o texto parado não ficar tão legível quanto no monitor:** seção 11, R5/R6.
    **Feito em 2026-12-11, só no monitor principal (2560×1440), no Chrome do notebook (`msi`), pelo Wi-Fi de casa e pelo Tailscale. Passou, pelo julgamento do dono, com uma questão de tamanho, não de nitidez.**
    - **A página:** o Chrome aceitou o vídeo (`avc1.640033`) nos três modos de descompressão; nenhum quadro descartado; a imagem exata chegou **idêntica à do desktop em todas as pausas** (resumo SHA-256 igual dos dois lados; 6 de 6 com o texto de teste, e de novo com a tela de verdade). O atraso "da captura até desenhado" que a página mostrou (cerca de 15,7 s) não vale: o relógio do notebook está uns 15,7 s à frente do desktop e a conta mistura os dois. O atraso só pode ser lido no próprio desktop (6 a 8 ms, G1).
    - **Palavras do dono, com o texto de teste:** "fica pequeno e rolando é impossível ler, ele rola muito rápido... parado eu até se me esforçar consigo ler mas fica pequeno... no tamanho real aumenta um pouco mas fica pequeno ainda". Explicação: a tela do notebook tem pontos bem menores que os do monitor do desktop; no "tamanho real" (um ponto do desktop em um ponto físico do notebook) o texto fica com uns 2/3 do tamanho a que ele está acostumado no notebook. O texto de teste também rola rápido de propósito.
    - **O agente acrescentou** "Ampliar 125%" e "Ampliar 150%" e trocou o texto de teste pela tela de verdade. **Veredito do dono:** "gostei mais do tamanho real escondendo o texto e tela cheia [...] vale deixar os 3 modos, real, 125 e 150, se eu quiser ver melhor eu deixo a janela menor cabendo nela e aumento pra 125 ou 150". Não relatou letra borrada. No modo ajustado em tela cheia, cada ponto do desktop ocupou 89% de um ponto do notebook; no "tamanho real", 100%.
    - **Decisão do dono para o produto:** três modos de tamanho, "tamanho real", "ampliar 125%" e "ampliar 150%", além do "ajustado à janela" do design; o preferido é "tamanho real" em tela cheia. Entra na Tarefa 12.
    - **Não feito:** o monitor 2 (1920×1200); o dono foi dormir. Rolando, só foi julgado o texto de teste.
    - **Visto de passagem:** no monitor 2 do desktop uma área grande (0,60 a 1920,1140) mudava cerca de 58 vezes por segundo durante a medição do medidor (vídeo ou animação; não perguntado). Com isso aberto, a imagem exata nunca sairia nesse monitor.
- [x] **G5.3: (dono) R9**, na página `teclas.html` (mostra cada tecla recebida, com `code`, `key` e modificadores), em tela cheia, no Chrome e no Edge: Alt+Tab, Esc, tecla Windows, Ctrl+W, Ctrl+T, Ctrl+Alt+Del. Anotar em uma tabela o que chegou à página. Aproveitar para anotar o que o notebook manda (isso alimenta os testes da Tarefa 5, e é o único momento em que esses dados são colhidos): ao digitar "ação, é, ã, ç, à"; uma tecla com AltGr; uma maiúscula com Shift; e as teclas de acento seguidas de algo que não combina (aspas e depois `f`, apóstrofo e depois `t`, acento e depois espaço). Se nesses casos o `key` chegar com dois caracteres de uma vez, a regra 2 da Tarefa 5 ("exatamente um caractere") perderia o acento: corrigir a regra e acrescentar o teste antes de implementar. **O que não chegar vira botão na página** (Tarefa 12).
    **Feito em 2026-12-11, só no Chrome do notebook (o Edge não foi testado). Passou.** A trava de teclas do navegador foi aceita em tela cheia (`navigator.keyboard.lock()` → sim).

    | Tecla, em tela cheia com a trava | Chegou à página? | Efeito no notebook |
    |---|---|---|
    | Alt+Tab | Sim (`AltLeft` e `Tab` com Alt, várias vezes) | Nenhum: não trocou de janela |
    | Esc (toque rápido) | Sim (`Escape`, 5 vezes) | Não saiu da tela cheia |
    | Tecla Windows | Sim (`MetaLeft`, 3 vezes) | Não abriu o menu Iniciar |
    | Ctrl+W | Sim (`KeyW` com Control, 2 vezes) | Não fechou a aba |
    | Ctrl+T | Sim (`KeyT` com Control, 2 vezes) | Não abriu aba |
    | Ctrl+Alt+Del | **Não**: chegou só o Ctrl+Alt; o Delete não | O Windows do notebook fica com ela. **Vira botão** (já previsto no design) |

    Para sair da tela cheia o dono fechou pelo X do navegador; segurar Esc por 2 s ou F11 também servem.

    **O que o notebook manda (para a Tarefa 5).** O teclado do notebook está no layout **Estados Unidos (Internacional)**, o mesmo do desktop: a tecla de acento chega como `key: "Dead"` (`Quote` para ´ e ', `Shift+Quote` para ¨ e ", `Shift+Backquote` para ~) e **o caractere pronto chega no `key` da tecla seguinte**; não houve eventos de composição (`isComposing` sempre falso).

    | Digitado | Eventos (keydown) | O que entrou na caixa |
    |---|---|---|
    | ç | `Quote` Dead, depois `KeyC` com `key: "ç"` | ç |
    | ã | `Shift+Backquote` Dead, depois `KeyA` com `key: "ã"` | ã |
    | é / á | `Quote` Dead, depois `KeyE` `"é"` / `KeyA` `"á"` | é / á |
    | AltGr+q | `ControlLeft`, `AltRight` com `key: "AltGraph"` (local 2), `KeyQ` com `key: "ä"` e modificador `AltGraph` | ä |
    | Shift+a | `KeyA` com `key: "A"`, modificador Shift | A |
    | aspas e depois espaço | `Shift+Quote` Dead, depois `Space` com `key: "\""` | " |
    | apóstrofo e depois f | `Quote` Dead, depois `KeyF` com **`key: "f"`** | **'f** (dois caracteres) |
    | aspas e depois t | `Shift+Quote` Dead, `Space` `"\""`, depois `KeyT` `"t"` | "t |

    **Achado para a regra 2 da Tarefa 5:** no caso "acento e depois algo que não combina", o `key` **não** chega com dois caracteres: chega `"f"`, e o acento fica perdido no `Dead` anterior. A caixa de texto recebeu `'f` porque o próprio Windows do notebook juntou os dois. Ou seja, se a página mandar só o `key` de cada tecla, "'" e depois "f" viraria só "f" no desktop. **A Tarefa 5 precisa de uma regra para isso antes de implementar** (por exemplo: a página manda o texto que o navegador inseriria, pelo `beforeinput`, ou o desktop reproduz a tecla morta). Decidir no G9.3. O AltGr chega com um `ControlLeft` falso antes, como o design previa (seção 7).
- [ ] **G5.4: Registrar e commitar.**
    **Em 2026-12-11:** o G5 do monitor principal foi registrado e commitado (`caa64ac`). A caixa fica aberta só pelo monitor 2, que é opcional (5 minutos com o dono no notebook; antes, perguntar o que anima esse monitor).

### G6 — Texto nos programas que o dono usa (R10)

- [x] **G6.1: `proto-teclas --espera 5`.** Programa comum, sem poderes a mais: espera 5 s e injeta, como texto, a frase `ação, é, ã, ç, à — teste 123` na janela em foco. O dono põe o foco, a cada rodada, no Bloco de Notas, no Claude, no terminal e no campo de endereço do navegador, e diz o que apareceu. Uma segunda rodada, `--com-shift`, injeta `Teste` como texto **com a tecla Shift mantida apertada** (pelo código de varredura): é assim que o produto vai entregar as maiúsculas, porque o Shift do notebook chega como tecla e a letra chega como texto. **Passa** em cada programa em que as duas frases chegam iguais. **Se falhar em algum:** aquele programa recebe as teclas pela posição (modo `PositionOnly` da Tarefa 5), com aviso na página sobre layouts diferentes.
    **Escrito em 2026-12-11, não rodado com o dono.** `prototipos/fase2/src/bin/proto-teclas.rs` e o módulo `src/injetar.rs` (com 3 testes). Conta regressiva com bipes, registra a janela em foco (título, classe e programa), digita um caractere por vez (`KEYEVENTF_UNICODE`) e mostra quantos eventos o Windows aceitou. No `--com-shift` o Shift é apertado pelo código de varredura e solto por um guarda, mesmo em erro. Um modo `--ensaio` abre uma janela própria, só digita se ela estiver em foco (confere antes de cada caractere) e compara o que chegou; rodado pelo agente em 2026-12-11 sem ninguém ao lado, **abortou sem digitar nada**, porque o foco estava em outro programa (é o comportamento certo). **Cuidado de quem rodar:** um programa comum não digita em janela aberta "como administrador"; usar o terminal e os demais programas abertos do jeito normal e anotar qual terminal foi.
    **Rodado com o dono em 2026-12-11, de manhã: passou nos quatro programas** (a contagem foi de 10 a 30 s, a pedido do dono, em vez de 5). O texto que apareceu foi conferido pelo dono, que o colou no chat ou mandou a imagem da tela:

    | Programa (janela em foco, lida pelo programa) | Eventos aceitos | Apareceu |
    |---|---|---|
    | Bloco de Notas (`Notepad.exe`, aplicativo da loja) | 56 de 56 | `ação, é, ã, ç, à — teste 123`, igual |
    | Claude (`claude.exe`, classe `Chrome_WidgetWin_1`), caixa de mensagem | 56 de 56 | igual |
    | Windows Terminal com Windows PowerShell, aberto do jeito normal | 56 de 56 | igual, na linha de comando |
    | Chrome, barra de endereço de uma aba nova | 56 de 56 | igual (o Chrome sugeriu a pesquisa; ninguém apertou Enter) |
    | Bloco de Notas, `--com-shift` | 1 Shift + 10 de 10 | `Teste`, igual (o Shift apertado não virou `TESTE` nem mudou o `e`) |

    Uma rodada do Chrome não valeu e foi repetida: no fim da contagem o foco estava na barra de tarefas (`Shell_TrayWnd`), porque o dono ainda clicava no ícone. Não testado: programa aberto como administrador (o plano já prevê que não funciona sem o serviço), o Edge e outros editores. **R10 passou:** texto Unicode chega certo nos programas que o dono usa, e a regra "Shift como tecla, letra como texto" funciona; o modo `PositionOnly` não é preciso para nenhum deles.
- [x] **G6.2: Registrar e commitar.**

### G7 — Conta do sistema dentro da sessão (R1 e R2)

- [x] **G7.1: `proto-sistema`**, com dois papéis no mesmo executável. **Serviço:** descobre a sessão que está na tela, lança o ajudante dentro dela com a conta do sistema e encerra quando o ajudante sair. **Ajudante:** a cada 2 s descobre qual ambiente está à vista, passa a capturar nele (refazendo a captura quando o Windows troca) e grava uma imagem com o nome do ambiente em `C:\ProgramData\RemDeskProto\` (pasta legível só pelo sistema, por administradores e pela conta do dono). Segue o roteiro do item G7.3 e **encerra sozinho 6 minutos depois de iniciar**, aconteça o que acontecer.
    **Escrito em 2026-12-11, não rodado como serviço.** `prototipos/fase2/src/bin/proto-sistema.rs` e o módulo `src/ambiente.rs`. Biblioteca nova: `windows-service` 0.8.1 (MIT ou Apache-2.0, prevista no plano), que trouxe `widestring` 1.2.1 (MIT ou Apache-2.0); árvore conferida com `cargo tree`: nenhuma GPL, AGPL, LGPL ou MPL. **Como foi feito (decisões do agente):**
    - **Serviço:** pega a sessão da tela (`WTSGetActiveConsoleSessionId`, tentando a cada 2 s por até 60 s), copia o **próprio token** (conta do sistema; `DuplicateTokenEx`), troca a sessão da cópia (`SetTokenInformation(TokenSessionId)`) e lança o ajudante com `CreateProcessAsUserW` em `winsta0\default`, com uma janela de console. Encerra à força em 7 minutos. Não usa o token do dono (`WTSQueryUserToken`), que daria a conta dele, e não a do sistema.
    - **Ajudante:** só captura o monitor principal (o que começa em (0, 0)). Cada captura roda em uma thread posta no ambiente à vista (`OpenInputDesktop` + `SetThreadDesktop`, antes de criar qualquer objeto da placa), que termina quando o ambiente muda; outra é aberta no novo. Grava uma imagem a cada 2 s (a cada 1 s na janela do "olho") e a primeira de cada ambiente assim que chega, anotando quanto tempo levou desde a troca e a fração de pontos claros (para "não é preto"). Mouse e teclado também vão por uma thread posta no ambiente à vista, e **só se ele não for a área de trabalho normal** (nada do roteiro cai num programa do dono).
    - **O roteiro distingue a tela bloqueada da UAC pela ordem**, não pelo nome: pelo que o agente conhece do Windows, as duas aparecem como o ambiente `Winlogon`. A primeira tela segura é o bloqueio; depois que a área de trabalho volta, a segunda é a UAC.
    - **Para o campo de senha aparecer**, o ajudante toca o Ctrl (não digita nada) e, se a tela quase não mudou em 2,5 s, dá um clique no alto da tela (8% da altura, onde não há botão). Nunca Enter nem Espaço.
    - **Depois do roteiro do bloqueio**, a captura e a digitação param até a área de trabalho voltar (para não gravar a senha verdadeira); 3 bipes longos avisam o dono que ele pode desbloquear.
    - **Na UAC**, o ajudante move o ponteiro, depois espera 15 s (2 bipes agudos no começo, 5 bipes nos últimos 5 s) para o dono pôr o ponteiro em cima de "Não", e clica onde o ponteiro está.
    - Encerra sozinho em 6 minutos (uma thread vigia solta o Shift e sai).
    - **Ajustes depois de uma revisão (2026-12-11):** o ambiente só conta como "tela segura" ou "área de trabalho" quando a mesma leitura se repete duas vezes seguidas ("não deu para ler" não muda nada); se a área de trabalho voltar antes de qualquer tecla, o roteiro volta a esperar o Win+L; nos primeiros 3 s de cada ambiente sai uma imagem a cada 0,5 s (o R1 pede a primeira boa em até 3 s); a primeira entrega de uma captura vale mesmo sem aviso de mudança se não for preta (numa tela que muda ela veio preta; numa tela parada, como a UAC, pode ser a única); a conferência do ponteiro termina no alto da tela, longe dos botões. **Defeito achado no ensaio e corrigido:** o registro usava `println!`, que entra em pânico quando a saída fecha, e o limite de tempo morria junto (o programa ficou rodando até ser encerrado à mão, sem digitar nada); agora a escrita na tela não derruba nada, e o ensaio com a saída fechada encerrou no tempo.
    - **Antes de rodar o remover (elevado), conferir sem elevar** que `sc.exe query RemDeskProto` está parado e que não há processo `proto-sistema`: com o ajudante vivo, a janela de permissão do próprio remover seria tomada como "a tela segura" do roteiro. Pelo mesmo motivo, o dono não abre nada que peça permissão antes do Win+L.
    - **Ensaio feito em 2026-12-11** como programa comum, só capturando (`ajudante --so-capturar --segundos 15`): ambiente `Default`, primeira imagem 0,38 s depois de começar, 8 imagens em 15 s, 2560×1440, encerrou sozinho no tempo. As imagens foram vistas e apagadas. **Não exercitado:** o lançamento como serviço, as telas seguras, o mouse e o teclado.
- [x] **G7.2: [AUTORIZAÇÃO]** Texto a pedir: "Instalar e rodar agora, por 6 minutos, um serviço de teste (`RemDeskProto`) com a conta do sistema neste desktop?" **Antes do sim, entregar ao dono o comando de remoção** (`prototipos/fase2/scripts/remover-proto-sistema.ps1`: para e apaga o serviço, apaga `C:\Program Files\RemDeskProto\` e `C:\ProgramData\RemDeskProto\`). O script de instalação copia o executável para `C:\Program Files\RemDeskProto\` e cria o serviço com início manual, sem reinício automático.
    **Scripts escritos em 2026-12-11, não rodados:** `prototipos/fase2/scripts/instalar-proto-sistema.ps1 -Usuario airod [-Registro <arquivo>]` (copia o executável, cria `C:\ProgramData\RemDeskProto\` com acesso só do sistema, dos administradores e leitura da conta do dono, cria o serviço com início manual pelo `New-Service` (o `sc.exe create` chamado pelo PowerShell 5.1 quebraria as aspas do caminho com espaço; o script lê o caminho de volta e desiste se não vier certo), mostra as ações de recuperação, que devem estar vazias, e o inicia uma vez) e `remover-proto-sistema.ps1 [-Registro <arquivo>]` (funciona com a instalação pela metade e mostra a conferência no fim). Sintaxe dos dois conferida pelo analisador do PowerShell. Rodam elevados: o dono clica em "Sim" na janela de permissão.
- [x] **G7.3: O roteiro, com o dono ao lado** (uma janela de console mostra cada passo e toca um bipe):
  1. **Bloqueio.** O dono aperta Win+L. Na tela bloqueada o ajudante: grava imagens; move o ponteiro e confere a posição; aperta uma tecla para o campo de senha aparecer; digita **como texto** `Teste-ação-123`; espera 10 s para o dono apertar o "olho" do campo; grava a imagem; apaga o campo; digita **como teclas, pela posição**, `Teste-acao-123`; espera o "olho"; grava; apaga o campo. **Nunca envia Enter.** Depois disso o ajudante para de capturar e de injetar até a área de trabalho voltar, para não gravar o dono digitando a senha verdadeira.
  2. O dono desbloqueia com a senha dele.
  3. **UAC.** O dono abre algo que peça permissão (por exemplo, o Bloco de Notas com "Executar como administrador"). O ajudante grava imagens e move o ponteiro; o dono então **põe o ponteiro em cima de "Não"** e não clica; ao bipe, o ajudante dá um clique onde o ponteiro está.
- [x] **G7.4: Ler o resultado.** **R1 passa se** as imagens da tela bloqueada e da UAC mostram o conteúdo de verdade (não preto), com o nome do ambiente seguro, e a primeira imagem boa depois de cada troca vem em até `3` s. **R2 passa se** o ponteiro se moveu nas duas telas, as duas frases aparecem no campo (o texto com acento e as teclas) e o clique fechou a UAC.
- [x] **G7.5: Remover** (script do G7.2), conferir que o serviço e as duas pastas sumiram (`sc.exe query RemDeskProto` responde que não existe), apagar as imagens copiadas, **registrar e commitar. Se R1 ou R2 falhar:** o caminho do serviço não serve; a alternativa é o login automático (abordagem A da seção 6.2) e **a decisão volta ao dono**. Exceção do design: se só o texto falhar, nas telas seguras tudo vai como tecla (a Tarefa 5 já prevê; a Tarefa 15 liga esse modo).

- **Resultado do G7, rodado com o dono em 2026-12-11 de manhã: R1 passou; R2 passou, com uma ressalva sobre o texto com acento.**
    - **Autorizações:** o dono autorizou instalar e rodar o serviço às 08:41 ("posso começar") e reinstalar para uma segunda rodada às 08:48 ("pode reinstalar"); clicou "Sim" nas três janelas de permissão (instalar, reinstalar, remover). Nenhuma regra de firewall, nenhum outro ajuste.
    - **Rodada 1 (08:42 a 08:45): não valeu para o R2.** As instruções do agente estavam confusas: o dono digitou o PIN logo que o campo apareceu (o ajudante tinha digitado 8 de 28 eventos quando a área de trabalho voltou) e respondeu ele mesmo à janela de permissão. Valeu para o R1 (imagens abaixo).
    - **Mudança no protótipo entre as rodadas (decisão do agente):** o próprio ajudante aperta e segura o "olho" do campo (55,1% da largura, 61,4% da altura) e põe o ponteiro em cima de "Não" na UAC (54,1%, 60,8%), posições medidas nas imagens da rodada 1 deste desktop. O dono só aperta Win+L, clica uma vez na tela do relógio, espera, desbloqueia e abre o Bloco de Notas como administrador.
    - **Achado: a "cortina" da tela bloqueada (o relógio) fica no ambiente `Default`, não no `Winlogon`.** Ao apertar Win+L, o ambiente à vista vira `Winlogon` por cerca de 0,6 s e volta a `Default`, com a imagem do relógio (capturada normalmente, 98% de pontos claros). O `Winlogon` só fica à vista quando a cortina sobe (um clique ou uma tecla), com o campo do PIN. Como o ajudante só injeta fora do `Default`, na rodada 2 ele ficou parado até o dono clicar. **Para o produto:** a cortina é a área de trabalho comum (o serviço precisa levantá-la com um clique ou tecla, como faria quem está na frente), e o `Winlogon` aparece só com o campo do PIN e com a UAC.
    - **Achado: o login do dono é o PIN do Windows Hello, e o campo aceita só números.** Nas duas frases (`Teste-ação-123` como texto e `Teste-acao-123` pela posição) o campo mostrou só `123` com o olho apertado: as letras foram recusadas pelo campo, não pelo Windows (28 de 28 e 30 de 30 eventos aceitos). Por isso **o texto com acento não foi provado numa tela segura**; os números chegaram nos dois modos. Para o produto basta: o dono digita o PIN de longe (números). Nenhuma tentativa errada de PIN foi enviada (o campo nunca recebeu Enter; o PIN não tem envio automático com número errado).
    - **R1 (imagens das telas seguras): passou.** Primeira imagem depois de cada troca, rodada 2: campo do PIN (`Winlogon`) 1,01 s; UAC (`Winlogon`) 1,02 s; volta à área de trabalho 0,98 s e 1,16 s; rodada 1: PIN 1,04 s, UAC 0,86 s. Todas com o conteúdo de verdade (campo "Inserir seu PIN" com `123` visível; diálogo "Controle de Conta de Usuário" do Bloco de Notas com "Sim" e "Não"). As de 1% de pontos claros são a tela do PIN, que é quase toda preta; foram vistas uma a uma. Limite: 3 s.
    - **R2 (mouse e teclado nas telas seguras): passou.** Ponteiro: nas duas telas, quatro posições pedidas e lidas de volta, todas iguais. Teclado: Ctrl, texto, teclas pela posição e Backspace aceitos por inteiro; os números chegaram e o Backspace apagou o campo. Botão do mouse apertado e solto no olho: o campo mostrou o texto. **UAC: o ajudante pôs o ponteiro em "Não" (o botão aparece destacado na imagem) e clicou; a janela fechou 0,10 s depois.**
    - **Bipes:** o dono não ouviu nenhum. Não foi investigado se o `Beep` de um processo do sistema na sessão dele não toca ou se o desktop não tem alto-falante para isso.
    - **Registros** (`servico.log`, `ajudante.log`) e imagens copiados para a pasta temporária da sessão para a leitura e apagados depois; nada entrou no repositório.
    - **Removido às 08:54:** `sc.exe query RemDeskProto` responde 1060 (não existe), as pastas `C:\Program Files\RemDeskProto` e `C:\ProgramData\RemDeskProto` não existem e não há processo `proto-sistema`.

### G8 — Ligado de longe, antes do login (R3 e R4)

Só depois de G2, G3 e G7 terem passado. **Este teste desliga o desktop: a sessão do agente acaba no meio.**

- [x] **G8.1: Acrescentar ao `proto-sistema` o modo de inicialização.** Desde que o serviço sobe: registra a hora; tenta a cada 2 s até existir uma sessão na tela e lança o ajudante nela (imagens a cada 2 s, mais 5 s de compressão de vídeo com o nome do compressor e o tempo por quadro); espera o endereço do Tailscale existir, tentando a cada 2 s e registrando quanto demorou; pede o certificado e roda o whois **com a conta do sistema** (ponto de atenção: até aqui os dois só foram chamados pela conta do dono); serve a página mínima do G3. **Encerra tudo 10 minutos depois de o Windows subir, ou 3 minutos depois de alguém entrar na conta.** Sem reinício automático.
  - **Feito em 2026-12-11** (`src/inicio.rs` e os modos `servico-inicio` e `ajudante-inicio` do `proto-sistema`; o instalador ganhou `-Inicio`). Como ficou:
    - **Serviço:** escreve tudo em `C:\ProgramData\RemDeskProto\inicio-<data_hora>\` (`servico.log`, `ajudante.log` e as imagens). Anota quanto tempo o Windows estava ligado ao subir. Lança o ajudante na sessão da tela e **o relança se ele cair**. Tailscale: endereço, depois estado `Running` com nome e login do dono, depois certificado, depois escuta na porta 443. **Nenhum passo desiste antes do prazo**: tenta a cada 2 s e anota quanto demorou.
    - **Certificado:** fica numa pasta fixa, `C:\ProgramData\RemDeskProto\cert\`. A conta do sistema o pede no ensaio e o reaproveita no reinício, para a página não esperar a emissão dentro dos 2 minutos do dono.
    - **Registro:** anota cada conexão TCP antes do whois e cada página servida.
    - **Prazos:**
      - Se já havia alguém na conta quando subiu (o ensaio), encerra em 6 minutos.
      - Senão, encerra 10 minutos depois de subir ou 3 minutos depois de alguém entrar na conta, o que vier antes. Ao subir com ninguém na conta, volta o próprio início para manual (`sc config ... start= demand`), para um único reinício.
      - Morte forçada em 11 minutos.
    - **Ajudante:** grava uma imagem a cada 2 s e anota os monitores a cada mudança. A cada 10 s anota quantas imagens novas a tela deu. Roda uma vez, em cada ambiente novo (parado há 3 s), **5 s do compressor da placa realimentando a última imagem a 30 quadros/s**, porque a tela de login fica parada. Encerra assim que alguém entra na conta.
      - **Não digita nada e nunca chega aos roteiros do G7.** O único movimento é "acordar a tela" (pedido de tela ligada e mouse 1 ponto, ida e volta), e só se o compressor não conseguir imagem nenhuma em 3 s.
    - **Diferença do texto acima:** os "10 minutos" contam de quando o serviço sobe, não do Windows; o serviço sobe segundos depois.
  - **Ensaiado pelo agente como programa comum:**
    - **Ajudante, 20 s no monitor principal:** compressor "NVIDIA H.264 Encoder MFT"; 150 quadros entraram e 150 saíram em 5 s; da entrada à saída, mediana de 4,9 ms e máximo de 8,3 ms. As imagens foram apagadas.
    - **Parte de rede, modo `ensaio-rede`:** achou o endereço, mas **o Tailscale deste desktop estava desligado** (`BackendState: Stopped`, `WantRunning: false`), e o programa ficou esperando, como devia. Com o Tailscale assim, o desktop ligado de longe não fica alcançável. **Religar antes do G8.3.**
  - **Firewall:** não existe regra "RemDesk prototipo (temporaria)" (conferido); as regras `Tailscale-In` liberam a entrada, como no G3 e no G5. O passo de firewall do G8.2 não se aplica.
- [x] **G8.2: [AUTORIZAÇÃO]** Texto a pedir: "Instalar o serviço de teste para iniciar junto com o Windows, para um único reinício, e manter a regra de firewall temporária até eu ler o resultado?" Entregar de novo o comando de remoção. No mesmo passo elevado, **apontar a regra de firewall temporária para o `proto-sistema.exe` de `C:\Program Files\RemDeskProto\`** (ela estava presa ao programa do G3 ou do G5; sem isso o S25 não alcança a página e o R4 "falharia" por defeito do teste) e conferir com `Get-NetFirewallRule -DisplayName "RemDesk prototipo (temporaria)" | Get-NetFirewallApplicationFilter`.
- [x] **G8.3: Ensaio com o dono ainda na conta** (um teste que custa um desligamento não pode falhar por bobagem). Iniciar o serviço à mão, no modo de inicialização; o dono abre a página no S25; o agente lê o registro. **Passa se** a conta do sistema obteve o certificado, o whois respondeu, a página abriu no S25 com o login do dono e o ajudante gravou imagens e comprimiu quadros. Assim, no teste de verdade a única coisa nova é "antes do login". Se o ensaio falhar, corrigir e repetir antes de seguir; se a conta do sistema não conseguir falar com o Tailscale de jeito nenhum, é falha do R4 (ver G8.7). Parar o serviço ao fim do ensaio.
  - **Feito em 2026-12-11.**
    - **G8.2:** o dono autorizou ("pode instalar"); o serviço foi instalado às 13:19 com `instalar-proto-sistema.ps1 -Usuario airod -Inicio`. Resultado: código 0, `PathName` `"C:\Program Files\RemDeskProto\proto-sistema.exe" servico-inicio`, conta `LocalSystem`, início `Auto`. Sem regra de firewall (não havia nenhuma a apontar). Antes disso, com autorização do dono ("pode ligar você"), o agente religou o Tailscale do desktop, que estava desligado (`tailscale up`, código 0; depois, `WantRunning: true` e `ForceDaemon: true`).
    - **G8.3, ensaio (13:19:40 a 13:25:40), na pasta `inicio-2026-12-11_13-19-40`: passou.**
      - **Tailscale:** pronto em 0,1 s. **O certificado foi obtido pela conta do sistema em 0,8 s** e guardado em `C:\ProgramData\RemDeskProto\cert\`; a escuta subiu em 0,9 s.
      - **Página no S25 (13:20:48):** mostrou o login do dono e o aparelho `s25-ultra-de-alexandre`. O registro anotou a conexão TCP, o whois feito pela conta do sistema ("login do dono; aceita") e a página servida.
      - **Ajudante:** compressão na área de trabalho comum com 150 quadros entrando e 150 saindo, mediana de 3,4 ms. O dono fez Win+L e clicou na tela do relógio. **Na tela do PIN (`Winlogon`), com a conta do sistema, o compressor deu 150 de 150 quadros, mediana de 3,7 ms e máximo de 7,9 ms**, e a captura seguiu gravando. Depois do desbloqueio, a captura voltou à área de trabalho comum.
      - **Resta como novidade no teste de verdade só o "antes do login".**
- [x] **G8.4: Passar o bastão antes de o dono desligar.** Escrever no `AGENTS.md`: que o teste está em curso, onde ficam os arquivos (`C:\ProgramData\RemDeskProto\`), o que ler neles, os critérios do G8.6 e o comando de remoção. Commitar. Entregar ao dono o roteiro do G8.5 por escrito.
- [x] **G8.5: (dono) O teste.** É também o **aceite 1 da fase 1**, que está pendente; anotar os dois resultados.
  1. Salvar o que estiver aberto. Deixar os monitores como ficam quando ele está fora. Desligar o desktop pelo "Desligar" do Windows.
  2. No S25, no 4G/5G, abrir a página do S22 e tocar em "Ligar". Anotar se ligou e em quantos segundos. **Se ficar em "ligando…" e não ligar** (pode ser o Android 16 barrando o pacote; ver "Pendências do dono" no `AGENTS.md`): ligar pelo botão do gabinete e seguir; o teste da fase 2 continua valendo, e o achado da fase 1 fica anotado à parte.
  3. Sem tocar no desktop, esperar 2 minutos na tela de login. Nesse tempo, abrir no S25 `https://desktop-air.tail7bce2d.ts.net/` e anotar o que apareceu.
  4. Entrar na conta e abrir uma sessão nova do agente.
  - **Primeira rodada, 2026-12-11 (feita pelo dono; o desktop foi desligado pelo menu Iniciar às 13:34:54):**
    - **Ligar pelo S22 (aceite 1 da fase 1): ligou.** O registro do próprio S22 (`/api/status`) mostra o pedido às 13:37:31 e o desktop respondendo ao ping 54 s depois. O Windows começou a subir às 13:37:40, 9 s depois do toque. É a primeira prova de que o pacote de ligar sai do S22 no Android 16. O S25 estava no 5G, com o Wi-Fi desligado (dito pelo dono): o aceite 1 passou.
    - **O Windows entrou sozinho na conta `airod`** às 13:38:06 (evento 7001 do Winlogon; `quser` mostra o login às 13:38), 27,6 s depois de ligar, e deixou a sessão bloqueada no PIN: foi isso que o dono viu ao voltar. Ninguém tocou no desktop. **A causa não foi confirmada.** A hipótese do agente é o ajuste do Windows "usar minhas informações de entrada para concluir a configuração automaticamente", que pode valer também depois de desligar pelo menu Iniciar. A chave `UserARSO` não aparece no registro, e a política não está definida. O agente não mudou nada.
    - **Por causa disso o teste ficou curto.** O ajudante do protótipo encerrava quando "alguém entrou na conta" (ele não distinguia sessão bloqueada de sessão desbloqueada), e parou 2,4 s depois de começar.
    - **Captura antes do login: funcionou.** O serviço subiu 25 s depois de o Windows ligar e lançou o ajudante na sessão 1 em 1,1 s. A primeira imagem do ambiente `Winlogon` veio 1,14 s depois: 2560x1440, a tela "Please wait" do Windows, sem precisar acordar a tela. Foram 3 imagens.
    - **Compressão antes do login: não medida** (o ajudante parou antes).
    - **Rede pela conta do sistema, sem ninguém tocar no desktop: funcionou.** Tailscale com endereço 58 s depois de ligar e `Running` aos 64,5 s; certificado reaproveitado; escuta aos 64,6 s; página servida ao S25 com o login do dono aos 66,7 s. Mas a sessão já existia desde os 27,6 s. Assim, não dá para separar o modo sem supervisão do Tailscale da entrada automática na conta.
    - **Achado para o produto:** depois de desligar pelo menu Iniciar e ligar pelo S22, o RemDesk encontra uma sessão bloqueada (o caso do G7), não a tela de login vazia. **O caso "ninguém na conta" continua sem prova.** Pode aparecer depois de uma falta de energia (o teste R6 do dono) ou com aquele ajuste desligado.
    - O serviço encerrou sozinho às 13:41:08 (3 min depois do "login"), com o início já voltado para manual.
  - **Segunda rodada, 2026-12-11: R3 e R4 passaram.**
    - **Correções antes da rodada (commit `bd8e8d8`):** o serviço e o ajudante passaram a parar só quando o dono desbloqueia a sessão (`WTSSessionInfoEx`), e não quando uma conta aparece. No ensaio (13:52 a 13:58), Win+L deu "bloqueada", o desbloqueio deu "desbloqueada", e a cortina da tela bloqueada foi capturada.
    - **Como foi:** o dono desligou pelo comando `shutdown /s /t 0`, e não pelo menu Iniciar. Às 13:56:11 tocou em "Ligar" no S25, no 5G, e o S22 registrou o desktop respondendo 46 s depois. **Desta vez o Windows não entrou sozinho na conta.** Isso reforça a hipótese de que a entrada automática vem do desligamento pelo menu Iniciar, mas a causa continua sem confirmação na documentação.
    - **R3 passou.** O serviço subiu 23,5 s depois de o Windows ligar e lançou o ajudante na sessão 1 em 1,1 s. O ajudante capturou o ambiente `Winlogon` desde 0,5 s: 99 imagens 2560x1440 da tela de login (relógio e data), até o dono desbloquear aos 192 s. Não precisou acordar a tela. **Compressão na tela de login: 150 de 150 quadros** pelo NVIDIA H.264 Encoder MFT; do quadro entrar até sair comprimido, mediana de 3,7 ms, 95% até 4,7 ms e máximo de 17,4 ms.
    - **R4 passou.** Com ninguém na conta, o Tailscale teve endereço 59 s depois de o Windows ligar e ficou `Running` aos 63 s (prova do modo sem supervisão). O certificado foi reaproveitado e a escuta começou aos 63 s. A página foi servida ao S25, com o login do dono, aos 200 s, com "conta aberta: ninguém (tela de login)".
    - **Achado para o produto:** na tela de login de um Windows recém-ligado, a cortina do relógio fica no ambiente `Winlogon`. Na sessão bloqueada (G7 e ensaio), ela fica no `Default`. O serviço do produto precisa acompanhar os dois.
    - **Aviso visto pelo dono:** o Chrome do S25 marca a página do S22 como "conexão não segura", porque ela é `http`. O tráfego anda cifrado dentro do Tailscale; o aviso só diz que a página não tem certificado HTTPS próprio. Isso não muda a fase 1.
    - O dono desbloqueou às 13:59:59; o ajudante parou na hora, e o serviço encerrou às 14:03:00. Sem processo `proto-sistema`, com início manual.
- [x] **G8.6: Ler o resultado** (sessão nova). **R3 passa se** há imagens de antes do login mostrando a tela de login, na resolução do monitor (o Windows subiu com tela mesmo com os monitores dormindo), e o compressor da placa produziu quadros antes do login. **R4 passa se** a página abriu no S25 antes do login, mostrando o login do dono, e o registro mostra o endereço do Tailscale pronto e o certificado obtido pela conta do sistema. Anotar os tempos: do serviço no ar até o Tailscale ter endereço, e até a página responder (isso dimensiona a espera da Tarefa 7).
- [x] **G8.7: Remover tudo** (feito em 2026-12-11, às 14:05, com o "pode remover" do dono: o serviço não existe (1060), as duas pastas sumiram, com o certificado da conta do sistema, e não sobrou processo; nenhuma regra de firewall tinha sido criada; as imagens da pasta temporária do agente foram apagadas) (serviço, as duas pastas, a regra de firewall temporária) e conferir. **Registrar e commitar. Se R3 falhar:** como no G7. **Se só a parte dos monitores falhar:** saídas do R8. **Se R4 falhar:** investigar (modo sem supervisão, ordem de início dos serviços, permissão da conta do sistema para falar com o Tailscale); sem jeito, a alternativa passa pelo login automático e **a decisão volta ao dono**.

### G9 — Fechar o portão

- [x] **G9.1: Tabela de resultados** dos onze riscos no `AGENTS.md` (passou, falhou, não testado e por quê; R11 fica para a Tarefa 13). Feita em 2026-12-11, no item "Portão 0, item G9.1" do `AGENTS.md`: R1 a R7, R9 e R10 passaram (com as ressalvas da tabela); R8 falhou sem ação e foi resolvido pela decisão do dono de acordar a tela.
- [x] **G9.2: Conferir que nada ficou no sistema:** nenhum serviço `RemDeskProto`, nenhuma regra "RemDesk prototipo", nenhuma pasta `RemDeskProto` em `Program Files`, `ProgramData` ou `%LOCALAPPDATA%`, nenhuma captura do `pktmon` rodando, o notebook sem a rota e sem o endereço a mais. **Conferido em 2026-12-11:** no notebook (comando rodado pelo dono), o Wi-Fi tem só `192.168.31.145`, por DHCP, e não há rota para `192.168.31.200`. A linha da coexistência não apareceu na saída do `netsh` nessa versão; no G4 ela foi desligada e conferida. No desktop: nenhum serviço, processo ou pasta `RemDeskProto` em `Program Files` e `ProgramData`, nada escutando na porta 443, e nenhum processo do `pktmon` (o estado do `pktmon` só aparece com elevação). **Sobras encontradas:** a pasta `%LOCALAPPDATA%\RemDeskProto` com o certificado e a chave do G3, e 12 regras de firewall "permitir entrada" (perfis Privado e Público) para os binários de teste da fase 1 em `D:\ia\remdesk\target\debug\`. Essas regras foram criadas pelo próprio Windows quando o dono respondeu ao aviso do firewall nos testes da fase 1, e não pelo Portão 0. **Apagadas com o "pode apagar" do dono, em 2026-12-11:** as 12 regras (elevado; restam 0 com "remdesk" no nome) e a pasta do certificado de teste. Se o monitor 2 do G5 for testado um dia, o `proto-video` pede um certificado novo.
- [x] **G9.3: Replanejar.** Reler as Tarefas 8 a 22 com os resultados na mão e corrigir este plano: qual compressor, qual formato de refinamento, quais atalhos viram botão, em quais programas e telas vale o modo "pela posição", os tempos de espera na inicialização. Cada decisão devolvida ao dono é tomada por ele antes de a tarefa correspondente começar.
    **Feito em 2026-12-11.** O que o Portão 0 mudou nas tarefas está na lista "Ajustes do G9.3", logo abaixo. As notas "(G9.3)" dentro das Tarefas 5, 8, 9, 10, 12, 13, 14, 15 e 17 apontam para ela.

    **Ajustes do G9.3** (decisões do agente, salvo onde diz "dono"):
    1. **Compressor (Tarefa 9):** o H.264 da placa pelo Media Foundation ("NVIDIA H.264 Encoder MFT"), sem a interface direta da NVIDIA. Ajustes medidos: até 60 quadros/s, 20.000 kbit/s, perfil High, nenhum quadro B (o compressor recusa o ajuste, mas não os produz). Cada quadro vai para a página assim que sai do compressor, com `TCP_NODELAY` na conexão. Com a tela parada, o compressor é realimentado com a última imagem quando precisa de um quadro completo (ao conectar, ou ao trocar de monitor ou de ambiente), porque o Windows só entrega imagem quando a tela muda (G8).
    2. **Refinamento (Tarefa 9):** PNG sem perda, feito fora da thread de captura, e mandado quando a tela **inteira** para (decisão do dono no G1). Imagem exata igual à anterior não é mandada de novo. A captura segue cada monitor pelo nome do Windows (`\\.\DISPLAY1`), não pela ordem.
    3. **Monitores dormindo (Tarefa 10, `power.rs`):** ao conectar, o programa pede tela ligada ao Windows e move o mouse 1 ponto, ida e volta (decisão do dono no R8). No G8, a tela de login recém-ligada já tinha imagem sem isso.
    4. **Teclas (Tarefas 5 e 12):** a regra "Shift como tecla, letra como texto" funcionou em todos os programas testados (G6). O modo `PositionOnly` fica só para as telas seguras (Tarefa 15), onde o layout do desktop vale; o do notebook é o mesmo, Estados Unidos (Internacional). **Tecla morta (achado do G5):** depois de um `Dead`, a página manda como texto o que o navegador inserir na tecla seguinte (evento `input` de um campo escondido), em vez do `key`. Assim, `'` seguido de `f` chega como `'f`. A Tarefa 12 confere isso repetindo a tabela do G5.3 no Chrome do notebook.
    5. **Atalhos (Tarefa 12):** em tela cheia no Chrome, só o Ctrl+Alt+Del não chega, e ele vira botão. O Edge não foi testado: a Tarefa 12 testa. Modos de tamanho: real, 125%, 150% e ajustado à janela (decisão do dono no G5).
    6. **Rede (Tarefas 8 e 13):** as regras `Tailscale-In`, do próprio Tailscale, já deixam entrar conexões no IP do Tailscale (perfis Privado e Domínio; o adaptador do Tailscale é Privado), e o G3, o G5 e o G8 funcionaram sem regra nossa. **Proposta para o dono:** o produto não cria regra de firewall própria (sai o ponto de autorização da Tarefa 13 e a regra da Tarefa 17). Se um teste da etapa 1 mostrar que ela faz falta, ela volta. Ao iniciar, o programa confere se `WeakHostReceive` continua desligado na placa com fio (é o que barra a rede de casa, G4) e escreve um aviso no registro se não estiver. O pedido do próprio desktop é recusado pelo endereço, porque o whois dele responde.
    7. **TLS (Tarefa 8):** `rustls` com o provedor `ring`, como no protótipo. O `ring` aparece como obsoleto por não ter troca de chaves pós-quântica, e o provedor padrão (`aws-lc-rs`) pediria CMake e NASM, que são instalações novas. Fica o `ring`; trocar depois é ponto de autorização.
    8. **Espera pela rede ao iniciar (Tarefa 7 e etapa 2):** no G8 o Tailscale teve endereço 59 s depois de o Windows ligar e ficou pronto aos 63 s. O serviço tenta a cada 2 s, sem desistir, e registra só as mudanças. O certificado pedido pela conta do sistema saiu em 0,8 s.
    9. **Serviço e ajudante (Tarefa 14):** o ajudante roda com uma cópia do token do próprio serviço trocada para a sessão da tela (G7). "Há uma conta na sessão" **não** quer dizer "o dono está usando": o serviço lê se a sessão está bloqueada (`WTSSessionInfoEx`; G8). Depois de desligar pelo menu Iniciar, o Windows entra sozinho na conta do dono e a deixa bloqueada (G8, primeira rodada); depois do `shutdown /s`, fica na tela de login. O serviço atende os dois casos.
    10. **Troca de ambiente (Tarefa 15):** a primeira imagem depois de cada troca veio em 0,86 a 1,16 s (limite de 3 s). A cortina do relógio fica no `Winlogon` na tela de login, e no `Default` na sessão bloqueada; nos dois casos o campo do PIN só aparece com um clique ou uma tecla, e o ambiente seguro aparece só com o campo e com a UAC. Mouse (apertar, segurar, soltar) e teclado funcionaram nas duas telas seguras.
    11. **Instalar (Tarefa 17):** pelo `New-Service`, com o caminho entre aspas (a pasta tem espaço). Antes de remover, conferir que o serviço está parado e que não sobrou processo.
    12. **O que continua sem prova:** texto com acento num campo de senha (o PIN do dono só tem números); programas abertos como administrador (só com o serviço, na etapa 2); o Edge; o monitor 2 no notebook (opcional); monitores desligados no botão; o R11, de fora de casa (Tarefa 13).

- [x] **G9.4: O dono confirma o começo da etapa 1.** Confirmado em 2026-12-11 ("Confirmo"), junto com o ajuste 6 do G9.3: o produto não cria regra de firewall própria. **O Portão 0 está fechado.**

---

## Etapa 1 — programa comum

As Tarefas 1 a 7 são lógica pura (`remdesk-host-core`), com o teste escrito antes do código. **Nenhuma delas depende de risco, exceto onde dito**; mesmo assim só começam depois do G9, salvo decisão do dono. As Tarefas 8 a 13 dependem do Windows e da página: estão descritas por inteiro, mas em esboço, e são detalhadas no G9.3.

| Tarefa | Depende de | Se o risco falhou |
|---|---|---|
| 1, 3, 4, 6 | nenhum | — |
| 2 | R7 | Com `tailscale serve`, a identidade vem de cabeçalhos: `parse_whois` e `admit` mudam |
| 5 | R2, R9, R10 (só os valores anotados no G5.3) | O modo `PositionOnly` já existe para isso |
| 7 | R4, R7 | A espera pela rede e a renovação mudam com `tailscale serve` |
| 8 | R7 (e R4 na etapa 2) | Replanejar com `tailscale serve` |
| 9 | R5, R6, R8 | Trocar compressor ou formato atrás de `VideoEncoder` |
| 10 | R10 | Modo `PositionOnly` por programa |
| 12 | R6, R9 | Atalhos que não chegam viram botões |
| 13 | R11 | Ajustar qualidade e resolução |

### Task 1: Senha e limite de tentativas

**Files:**
- Create: `crates/remdesk-host-core/Cargo.toml`, `src/lib.rs`, `src/password.rs`, `src/limiter.rs`

**Interfaces:**
- Produces:
  ```rust
  // lib.rs
  #[derive(Clone, PartialEq, Eq, Hash, Debug)] pub struct DeviceId(pub String);   // identificador estável do aparelho no Tailscale

  // password.rs
  pub const MIN_PASSWORD_CHARS: usize = 10;
  pub const MAX_PASSWORD_BYTES: usize = 1024;
  #[derive(Debug, PartialEq)] pub enum PasswordError { TooShort, TooLong, HashFailed }
  pub fn hash_password(plain: &str) -> Result<String, PasswordError>;          // Argon2id, texto no formato PHC
  #[derive(Debug, PartialEq)] pub enum Verify { Ok, Wrong, NotSet, Corrupt }
  pub fn verify_password(stored: Option<&str>, plain: &str) -> Verify;

  // limiter.rs
  pub const FREE_FAILURES: u32 = 4;                 // o 5º erro bloqueia
  pub const FIRST_BLOCK: Duration = Duration::from_secs(60);
  pub const MAX_BLOCK: Duration = Duration::from_secs(900);
  #[derive(Debug, PartialEq)] pub enum Gate { Allowed, Blocked { retry_after_secs: u64 } }
  pub struct LoginLimiter { /* por DeviceId: erros seguidos e fim do bloqueio */ }
  impl LoginLimiter {
      pub fn new() -> Self;
      pub fn check(&self, dev: &DeviceId, now: Instant) -> Gate;
      pub fn on_failure(&mut self, dev: &DeviceId, now: Instant) -> Gate;   // o que passa a valer depois deste erro
      pub fn on_success(&mut self, dev: &DeviceId);                         // zera o contador daquele aparelho
  }
  ```

Regra do limite: erros 1 a 4 não bloqueiam; o 5º bloqueia por 60 s; cada erro seguinte dobra (120, 240, 480, 900, 900…). Quem chama consulta `check` **antes** de conferir a senha: durante o bloqueio, nem a senha certa é conferida. `retry_after_secs` arredonda para cima.

- [x] **Step 1: Criar o pacote** (`cargo add argon2`; nesta e nas próximas tarefas, cada dependência entra com `cargo add` na tarefa que primeiro a usa: `serde`, `serde_json`, `subtle`; conferir a árvore de licenças) e **escrever os testes que falham:**

  ```rust
  // password.rs
  #[test] fn minimo_de_10_contado_em_letras_nao_em_bytes() {
      assert_eq!(hash_password("123456789"), Err(PasswordError::TooShort));
      assert_eq!(hash_password("açãoçãoçã"), Err(PasswordError::TooShort));   // 9 letras, 15 bytes
      assert!(hash_password("açãoçãoçãé").is_ok());                           // 10 letras
  }
  #[test] fn confere_certa_e_errada() {
      let h = hash_password("correta cavalo 1").unwrap();
      assert!(h.starts_with("$argon2id$"));
      assert_eq!(verify_password(Some(&h), "correta cavalo 1"), Verify::Ok);
      assert_eq!(verify_password(Some(&h), "correta cavalo 2"), Verify::Wrong);
  }
  #[test] fn sem_senha_ou_com_arquivo_estragado_nunca_abre() {
      assert_eq!(verify_password(None, "qualquer coisa"), Verify::NotSet);
      assert_eq!(verify_password(Some(""), ""), Verify::Corrupt);
      assert_eq!(verify_password(Some("lixo"), "lixo"), Verify::Corrupt);
  }
  #[test] fn senha_gigante_e_recusada_sem_calcular() {
      let h = hash_password("correta cavalo 1").unwrap();
      assert_eq!(hash_password(&"a".repeat(MAX_PASSWORD_BYTES + 1)), Err(PasswordError::TooLong));
      assert_eq!(verify_password(Some(&h), &"a".repeat(MAX_PASSWORD_BYTES + 1)), Verify::Wrong);
  }

  // limiter.rs
  fn dev(s: &str) -> DeviceId { DeviceId(s.into()) }
  const S: fn(u64) -> Duration = Duration::from_secs;
  #[test] fn quatro_erros_passam_o_quinto_bloqueia_60s() {
      let t = Instant::now(); let mut l = LoginLimiter::new(); let a = dev("a");
      for _ in 0..4 { assert_eq!(l.on_failure(&a, t), Gate::Allowed); }
      assert_eq!(l.on_failure(&a, t), Gate::Blocked { retry_after_secs: 60 });
      assert_eq!(l.check(&a, t + S(59)), Gate::Blocked { retry_after_secs: 1 });
      assert_eq!(l.check(&a, t + S(60)), Gate::Allowed);
  }
  #[test] fn cada_novo_erro_dobra_ate_15_minutos() {
      let mut t = Instant::now(); let mut l = LoginLimiter::new(); let a = dev("a");
      for _ in 0..4 { l.on_failure(&a, t); }
      for esperado in [60, 120, 240, 480, 900, 900] {
          assert_eq!(l.on_failure(&a, t), Gate::Blocked { retry_after_secs: esperado });
          t += S(esperado);
      }
  }
  #[test] fn o_bloqueio_e_por_aparelho() {
      let t = Instant::now(); let mut l = LoginLimiter::new();
      for _ in 0..5 { l.on_failure(&dev("a"), t); }
      assert_eq!(l.check(&dev("b"), t), Gate::Allowed);
  }
  #[test] fn acerto_zera_so_aquele_aparelho() {
      let t = Instant::now(); let mut l = LoginLimiter::new();
      for _ in 0..4 { l.on_failure(&dev("a"), t); l.on_failure(&dev("b"), t); }
      l.on_success(&dev("a"));
      assert_eq!(l.on_failure(&dev("a"), t), Gate::Allowed);
      assert_eq!(l.on_failure(&dev("b"), t), Gate::Blocked { retry_after_secs: 60 });
  }
  ```

- [x] **Step 2: Rodar e ver falhar.** `cargo test -p remdesk-host-core` → não compila por símbolos ausentes.
- [x] **Step 3: Implementar** `password.rs` (parâmetros padrão do `argon2`, sal aleatório) e `limiter.rs`.
- [x] **Step 4: Rodar e ver passar.** `cargo test -p remdesk-host-core` → 8 testes. **Feito em 2026-12-11:** 8 testes passam; `cargo add` escolheu `argon2` 0.6.0 (árvore só com MIT ou Apache-2.0; nenhuma ferramenta nova pedida); `clippy -D warnings` e `fmt --check` limpos no pacote novo; `cargo test --workspace` com 90, 5, 13 e 8.
- [x] **Step 5: Commit.** `git add crates/remdesk-host-core Cargo.lock AGENTS.md` e `git commit -m "feat(fase2): senha e limite de tentativas por aparelho"`

---

### Task 2: Identidade e origem

**Files:**
- Create: `crates/remdesk-host-core/src/identity.rs`, `src/origin.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Produces:
  ```rust
  // identity.rs
  #[derive(Clone, Debug, PartialEq)]
  pub struct WhoIs { pub stable_id: String, pub node_name: String, pub login: String, pub tagged: bool }
  pub fn parse_whois(json: &str) -> Option<WhoIs>;       // saída de `tailscale whois --json`
  #[derive(Debug, PartialEq)] pub enum Refusal { Loopback, OwnMachine, UnknownDevice, Tagged, OtherLogin }
  pub struct IdentityPolicy { pub owner_login: String, pub own_addrs: Vec<IpAddr>, pub dev_loopback: bool }
  impl IdentityPolicy { pub fn admit(&self, peer: IpAddr, whois: Option<&WhoIs>) -> Result<DeviceId, Refusal>; }

  // origin.rs
  pub fn host_ok(host_header: &str, expected_host: &str, port: u16) -> bool;
  pub fn origin_ok(origin: Option<&str>, expected_origin: &str, required: bool) -> bool;
  ```

Formato lido neste desktop em 2026-12-10 (`tailscale` 1.106.4): `Node.StableID`, `Node.Name` (termina em ponto), `Node.Tags` (**a chave não existe** em aparelho sem tag), `UserProfile.LoginName`. Endereço desconhecido: o comando sai com código 1 e `peer not found` (quem chama passa `None`). **O whois do próprio desktop responde normalmente**; por isso `admit` confere o endereço antes de olhar o whois.

Ordem de `admit`: origem `127.0.0.0/8` ou `::1` → com `dev_loopback`, `Ok(DeviceId("dev-loopback"))`; sem, `Loopback`. Origem em `own_addrs` (comparada depois de `to_canonical()`) → `OwnMachine`. `whois` ausente → `UnknownDevice`. `tagged` → `Tagged`. Login diferente do dono (sem diferenciar maiúsculas) → `OtherLogin`. Senão `Ok(DeviceId(stable_id))`.

`host_ok`: aceita só `expected_host`, com ou sem `:port`, sem diferenciar maiúsculas. `origin_ok`: ausente → `!required`; presente → igual a `expected_origin`; `"null"` → recusa.

- [x] **Step 1: Escrever os testes que falham:**

  ```rust
  // identity.rs
  const CEL: &str = r#"{"Node":{"StableID":"nABC","Name":"celular.example.ts.net.","Addresses":["100.64.0.7/32"]},"UserProfile":{"LoginName":"dono@example.com"},"CapMap":null}"#;
  fn pol(dev_loopback: bool) -> IdentityPolicy { IdentityPolicy { owner_login: "dono@example.com".into(),
      own_addrs: vec!["100.64.0.1".parse().unwrap(), "fd7a:115c:a1e0::1".parse().unwrap()], dev_loopback } }
  fn ip(s: &str) -> IpAddr { s.parse().unwrap() }
  #[test] fn le_a_resposta_do_whois() {
      assert_eq!(parse_whois(CEL), Some(WhoIs { stable_id: "nABC".into(), node_name: "celular.example.ts.net".into(),
                                                login: "dono@example.com".into(), tagged: false }));
  }
  #[test] fn tags_marcam_aparelho_sem_dono() {
      let j = CEL.replace(r#""StableID""#, r#""Tags":["tag:servidor"],"StableID""#);
      assert!(parse_whois(&j).unwrap().tagged);
  }
  #[test] fn resposta_ruim_e_none() { for s in ["", "{", "{}", r#"{"Node":{}}"#, "peer not found"] { assert_eq!(parse_whois(s), None, "{s}"); } }
  #[test] fn admite_o_aparelho_do_dono() {
      assert_eq!(pol(false).admit(ip("100.64.0.7"), parse_whois(CEL).as_ref()), Ok(DeviceId("nABC".into())));
      let maiusc = WhoIs { login: "Dono@Example.com".into(), ..parse_whois(CEL).unwrap() };
      assert!(pol(false).admit(ip("100.64.0.7"), Some(&maiusc)).is_ok());
  }
  #[test] fn recusas() {
      let w = parse_whois(CEL).unwrap(); let p = pol(false);
      assert_eq!(p.admit(ip("100.64.0.9"), None), Err(Refusal::UnknownDevice));
      assert_eq!(p.admit(ip("100.64.0.7"), Some(&WhoIs { login: "outra@example.com".into(), ..w.clone() })), Err(Refusal::OtherLogin));
      assert_eq!(p.admit(ip("100.64.0.7"), Some(&WhoIs { tagged: true, ..w.clone() })), Err(Refusal::Tagged));
      // o próprio desktop: recusado mesmo com um whois que diz que é do dono
      assert_eq!(p.admit(ip("100.64.0.1"), Some(&w)), Err(Refusal::OwnMachine));
      assert_eq!(p.admit(ip("::ffff:100.64.0.1"), Some(&w)), Err(Refusal::OwnMachine));
      assert_eq!(p.admit(ip("fd7a:115c:a1e0::1"), Some(&w)), Err(Refusal::OwnMachine));
      assert_eq!(p.admit(ip("127.0.0.1"), Some(&w)), Err(Refusal::Loopback));
      assert_eq!(p.admit(ip("::1"), None), Err(Refusal::Loopback));
  }
  #[test] fn modo_de_desenvolvimento_so_abre_o_loopback() {
      assert_eq!(pol(true).admit(ip("127.0.0.1"), None), Ok(DeviceId("dev-loopback".into())));
      assert_eq!(pol(true).admit(ip("100.64.0.9"), None), Err(Refusal::UnknownDevice));
      assert_eq!(pol(true).admit(ip("100.64.0.1"), None), Err(Refusal::OwnMachine));
  }

  // origin.rs
  #[test] fn host_so_pelo_nome_exato() {
      for (h, ok) in [("pc.example.ts.net", true), ("pc.example.ts.net:443", true), ("PC.Example.TS.net", true),
                      ("pc.example.ts.net:8443", false), ("pc", false), ("100.64.0.1", false), ("100.64.0.1:443", false),
                      ("outro.example.ts.net", false), ("pc.example.ts.net.evil.com", false), ("", false)] {
          assert_eq!(host_ok(h, "pc.example.ts.net", 443), ok, "{h}");
      }
  }
  #[test] fn origin_igual_ou_ausente() {
      let e = "https://pc.example.ts.net";
      assert!(origin_ok(None, e, false));
      assert!(!origin_ok(None, e, true));
      assert!(origin_ok(Some("https://pc.example.ts.net"), e, true));
      for o in ["http://pc.example.ts.net", "https://pc.example.ts.net:8443", "https://evil.example.com", "null", ""] {
          assert!(!origin_ok(Some(o), e, false), "{o}");
      }
  }
  ```

- [x] **Step 2: Rodar e ver falhar.** `cargo test -p remdesk-host-core`
- [x] **Step 3: Implementar** `identity.rs` (leitura com `serde_json`) e `origin.rs`.
- [x] **Step 4: Rodar e ver passar.** **Feito em 2026-12-11:** 16 testes no pacote (8 novos); `serde_json` 1.0.157 entrou pelo `cargo add` (árvore: MIT, Apache-2.0 ou Unlicense/MIT); clippy e fmt limpos; `cargo test --workspace` com 90, 5, 13 e 16. Duas escolhas do agente: o `Origin` é comparado sem diferenciar maiúsculas, como o `Host`; e uma chave `Tags` que não seja lista conta como "tem tag" (recusa).
- [x] **Step 5: Commit** dos arquivos da tarefa: `feat(fase2): identidade pelo Tailscale e conferencia de Host e Origin`.

---

### Task 3: Sessão, reconexão e uma conexão por vez

**Files:**
- Create: `crates/remdesk-host-core/src/session.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Produces:
  ```rust
  pub const RECONNECT_GRACE: Duration = Duration::from_secs(300);
  #[derive(Clone, Copy, PartialEq, Eq, Debug)] pub struct ConnId(pub u64);
  #[derive(Debug, PartialEq)] pub enum Attach { Ok { conn: ConnId, replaced: Option<ConnId> }, Refused }
  pub struct SessionManager { /* no máximo uma sessão: aparelho, código, conexão atual, início da contagem */ }
  impl SessionManager {
      pub fn new() -> Self;
      /// Depois da senha certa. Encerra a sessão anterior; devolve a conexão que deve receber "outro aparelho assumiu".
      pub fn open(&mut self, dev: DeviceId, token: String, now: Instant) -> Option<ConnId>;
      /// Na abertura do WebSocket.
      pub fn attach(&mut self, token: &str, dev: &DeviceId, now: Instant) -> Attach;
      /// O WebSocket fechou: começa a contagem dos 300 s, se `conn` ainda era a conexão atual.
      pub fn detach(&mut self, conn: ConnId, now: Instant);
      pub fn current(&self) -> Option<ConnId>;
  }
  ```

O código da sessão (32 bytes aleatórios, em hexadecimal) é sorteado por quem chama (Tarefa 8) e fica só na memória da página: recarregar a página pede a senha de novo. `attach` compara o código em tempo constante (`subtle`).

- [x] **Step 1: Escrever os testes que falham** (`dev` e `S` como na Tarefa 1):

  ```rust
  fn ok(a: Attach) -> ConnId { match a { Attach::Ok { conn, .. } => conn, _ => panic!("recusado") } }
  #[test] fn sessao_nova_derruba_a_anterior_e_ela_nao_volta_sozinha() {
      let t = Instant::now(); let mut m = SessionManager::new();
      assert_eq!(m.open(dev("a"), "tok-a".into(), t), None);
      let c1 = ok(m.attach("tok-a", &dev("a"), t));
      assert_eq!(m.open(dev("b"), "tok-b".into(), t), Some(c1));
      assert_eq!(m.attach("tok-a", &dev("a"), t), Attach::Refused);
      assert_eq!(m.current(), None);
      let c2 = ok(m.attach("tok-b", &dev("b"), t));
      m.detach(c1, t);                                   // o fechamento atrasado da conexão antiga não afeta a nova
      assert_eq!(m.current(), Some(c2));
  }
  #[test] fn reconecta_sem_senha_por_ate_300_s() {
      let t = Instant::now(); let mut m = SessionManager::new();
      m.open(dev("a"), "tok".into(), t);
      let c = ok(m.attach("tok", &dev("a"), t)); m.detach(c, t + S(10));
      let c = ok(m.attach("tok", &dev("a"), t + S(309))); m.detach(c, t + S(400));
      assert_eq!(m.attach("tok", &dev("a"), t + S(700)), Attach::Refused);
  }
  #[test] fn sessao_aberta_e_nunca_usada_vence_em_300_s() {
      let t = Instant::now(); let mut m = SessionManager::new();
      m.open(dev("a"), "tok".into(), t);
      assert_eq!(m.attach("tok", &dev("a"), t + S(300)), Attach::Refused);
  }
  #[test] fn codigo_de_outro_aparelho_ou_errado_e_recusado() {
      let t = Instant::now(); let mut m = SessionManager::new();
      m.open(dev("a"), "tok".into(), t);
      assert_eq!(m.attach("tok", &dev("b"), t), Attach::Refused);
      for errado in ["", "to", "tok2", "TOK"] { assert_eq!(m.attach(errado, &dev("a"), t), Attach::Refused, "{errado}"); }
      assert!(matches!(m.attach("tok", &dev("a"), t), Attach::Ok { .. }));
  }
  #[test] fn segunda_conexao_com_o_mesmo_codigo_substitui_a_primeira() {
      let t = Instant::now(); let mut m = SessionManager::new();
      m.open(dev("a"), "tok".into(), t);
      let c1 = ok(m.attach("tok", &dev("a"), t));
      assert_eq!(m.attach("tok", &dev("a"), t), Attach::Ok { conn: ConnId(c1.0 + 1), replaced: Some(c1) });
  }
  ```

- [x] **Step 2: Rodar e ver falhar.**
- [x] **Step 3: Implementar** `session.rs`.
- [x] **Step 4: Rodar e ver passar.** **Feito em 2026-12-11:** 21 testes no pacote (5 novos); `subtle` 2.6.1 (BSD-3-Clause) entrou pelo `cargo add`; clippy e fmt limpos; `cargo test --workspace` com 90, 5, 13 e 21. Escolha do agente: uma sessão vencida é apagada na primeira tentativa recusada.
- [x] **Step 5: Commit:** `feat(fase2): sessao, reconexao e uma conexao por vez`.

---

### Task 4: Monitores e posição do mouse

**Files:**
- Create: `crates/remdesk-host-core/src/geometry.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Produces:
  ```rust
  #[derive(Clone, Debug, PartialEq, Serialize)]
  pub struct Monitor { pub id: u32, pub x: i32, pub y: i32, pub w: u32, pub h: u32, pub primary: bool }  // pixels físicos
  #[derive(Clone, Debug, PartialEq, Default)] pub struct Layout { pub monitors: Vec<Monitor> }
  impl Layout {
      pub fn pick(&self, wanted: Option<u32>) -> Option<&Monitor>;       // o pedido; se sumiu ou None, o principal; sem monitores, None
      pub fn virtual_bounds(&self) -> Option<(i32, i32, u32, u32)>;      // x, y, largura, altura da área que junta todos
      pub fn to_pixel(&self, monitor: u32, nx: u16, ny: u16) -> Option<(i32, i32)>;
      pub fn to_absolute(&self, monitor: u32, nx: u16, ny: u16) -> Option<(i32, i32)>;   // 0..=65535 na área virtual
  }
  ```

A página manda a posição como fração do monitor mostrado: `nx`, `ny` de 0 a 65535. `px = x + round(nx × (w − 1) / 65535)`. Para o Windows (movimento absoluto na área virtual): `ax = round((px − vx) × 65535 / (vw − 1))`; o mesmo para y.

- [x] **Step 1: Escrever os testes que falham.** Dois monitores como os do dono: o segundo à esquerda, em coordenadas negativas.

  ```rust
  fn casa() -> Layout { Layout { monitors: vec![
      Monitor { id: 1, x: 0, y: 0, w: 2560, h: 1440, primary: true },
      Monitor { id: 2, x: -1920, y: 120, w: 1920, h: 1200, primary: false } ] } }
  #[test] fn area_virtual_comeca_no_negativo() { assert_eq!(casa().virtual_bounds(), Some((-1920, 0, 4480, 1440))); }
  #[test] fn cantos_em_pixels() {
      let l = casa();
      assert_eq!(l.to_pixel(1, 0, 0), Some((0, 0)));
      assert_eq!(l.to_pixel(1, 65535, 65535), Some((2559, 1439)));
      assert_eq!(l.to_pixel(2, 0, 0), Some((-1920, 120)));
      assert_eq!(l.to_pixel(2, 65535, 65535), Some((-1, 1319)));
  }
  #[test] fn cantos_no_formato_do_windows() {
      let l = casa();
      assert_eq!(l.to_absolute(2, 0, 0), Some((0, 5465)));             // (-1920, 120)
      assert_eq!(l.to_absolute(2, 65535, 65535), Some((28078, 60070))); // (-1, 1319)
      assert_eq!(l.to_absolute(1, 0, 0), Some((28093, 0)));            // (0, 0)
      assert_eq!(l.to_absolute(1, 65535, 65535), Some((65535, 65535)));
  }
  #[test] fn monitor_que_sumiu_cai_para_o_principal() {
      let l = casa();
      assert_eq!(l.pick(Some(2)).unwrap().id, 2);
      assert_eq!(l.pick(Some(7)).unwrap().id, 1);
      assert_eq!(l.pick(None).unwrap().id, 1);
      assert_eq!(l.to_pixel(7, 0, 0), None);                           // posição em monitor que não existe é descartada
      assert_eq!(Layout::default().pick(None), None);
      assert_eq!(Layout::default().to_absolute(1, 0, 0), None);
  }
  #[test] fn um_monitor_so_de_um_pixel_nao_divide_por_zero() {
      let l = Layout { monitors: vec![Monitor { id: 1, x: 0, y: 0, w: 1, h: 1, primary: true }] };
      assert_eq!(l.to_absolute(1, 65535, 65535), Some((0, 0)));
  }
  ```

  (Conta de `28078`: pixel −1 fica a 1919 da borda; 1919 × 65535 / 4479 = 28078,07.)

- [x] **Step 2: Rodar e ver falhar.**
- [x] **Step 3: Implementar** `geometry.rs` com aritmética de 64 bits.
- [x] **Step 4: Rodar e ver passar.** **Feito em 2026-12-11:** 26 testes no pacote (5 novos); `serde` 1.0.230 (com `derive`) entrou pelo `cargo add` e trouxe a licença Unicode-3.0 do `unicode-ident`, permissiva; clippy e fmt limpos; `cargo test --workspace` com 90, 5, 13 e 26. Escolha do agente: sem monitor marcado como principal, `pick` cai para o primeiro da lista.
- [x] **Step 5: Commit:** `feat(fase2): monitores e conversao de posicao do mouse`.

---

### Task 5: Teclas, AltGr e "nenhuma tecla presa"

> **(G9.3)** Tecla morta: ver o ajuste 4 do G9.3. A regra 1 (`Dead` → `Ignore`) continua; o texto da tecla seguinte vem da página, pelo evento `input`.

**Files:**
- Create: `crates/remdesk-host-core/src/keys.rs`, `src/pressed.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Produces:
  ```rust
  // keys.rs — a página manda os fatos; a decisão é aqui, onde tem teste
  #[derive(Clone, Debug, PartialEq, Deserialize)]
  pub struct KeyEvent { pub code: String, pub key: String, pub down: bool,
                        pub ctrl: bool, pub alt: bool, pub meta: bool, pub altgr: bool }
  #[derive(Clone, Copy, PartialEq, Debug)] pub enum KeyMode { Mixed, PositionOnly }
  #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub struct Scan { pub code: u16, pub extended: bool }
  #[derive(Clone, PartialEq, Debug)] pub enum KeyAction { Text { s: String, altgr: bool }, Key { scan: Scan, down: bool }, Ignore }
  pub fn scan_of(code: &str) -> Option<Scan>;                  // `KeyboardEvent.code` → código de varredura (conjunto 1)
  pub fn classify(ev: &KeyEvent, mode: KeyMode) -> KeyAction;

  // pressed.rs
  #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Deserialize)] #[serde(rename_all = "snake_case")]
  pub enum Button { Left, Right, Middle }
  #[derive(Clone, PartialEq, Debug)] pub enum Inject { Text(String), Key { scan: Scan, down: bool }, Button { b: Button, down: bool } }
  pub struct Pressed { /* teclas e botões apertados no desktop por esta conexão */ }
  impl Pressed {
      pub fn new() -> Self;
      pub fn key(&mut self, a: KeyAction) -> Vec<Inject>;
      pub fn button(&mut self, b: Button, down: bool) -> Vec<Inject>;
      pub fn release_all(&mut self) -> Vec<Inject>;            // foco perdido, conexão caída, troca de sessão
  }
  ```

Regra de `classify` em `Mixed` (seção 8.5), nesta ordem:
1. `key` é `"Dead"` → `Ignore` (o caractere pronto vem no evento seguinte).
2. `key` tem exatamente um caractere **e** (`altgr` **ou** nem `ctrl`, nem `alt`, nem `meta`) → ao apertar, `Text`; ao soltar, `Ignore`.
3. Senão → `Key` com `scan_of(code)`; `code` desconhecido → `Ignore`.

Em `PositionOnly`, só a regra 3. `Pressed::key`: `Text` com `altgr` solta antes os Ctrl e Alt que estiverem apertados (o Windows enxerga AltGr como Ctrl+Alt; sem isso o texto chegaria como atalho); soltar uma tecla que não está apertada não gera nada; apertar de novo uma tecla já apertada passa (repetição).

- [x] **Step 1: Escrever os testes que falham.** Antes, conferir com as anotações do G5.3 que os valores de `key`, `code` e `altgr` abaixo são os que o Chrome do notebook manda; se forem outros, corrigir os testes primeiro e registrar.

  ```rust
  // keys.rs
  fn ev(code: &str, key: &str, mods: &str) -> KeyEvent { KeyEvent { code: code.into(), key: key.into(), down: true,
      ctrl: mods.contains('c'), alt: mods.contains('a'), meta: mods.contains('m'), altgr: mods.contains('g') } }
  fn sc(code: u16, extended: bool) -> Scan { Scan { code, extended } }
  #[test] fn tabela_de_teclas() {
      for (code, s) in [("KeyA", sc(0x1E, false)), ("Digit1", sc(0x02, false)), ("Enter", sc(0x1C, false)),
          ("NumpadEnter", sc(0x1C, true)), ("Escape", sc(0x01, false)), ("Tab", sc(0x0F, false)), ("Space", sc(0x39, false)),
          ("Backspace", sc(0x0E, false)), ("ShiftLeft", sc(0x2A, false)), ("ShiftRight", sc(0x36, false)),
          ("ControlLeft", sc(0x1D, false)), ("ControlRight", sc(0x1D, true)), ("AltLeft", sc(0x38, false)),
          ("AltRight", sc(0x38, true)), ("MetaLeft", sc(0x5B, true)), ("ContextMenu", sc(0x5D, true)),
          ("F1", sc(0x3B, false)), ("F12", sc(0x58, false)), ("Delete", sc(0x53, true)), ("Insert", sc(0x52, true)),
          ("Home", sc(0x47, true)), ("End", sc(0x4F, true)), ("PageUp", sc(0x49, true)), ("PageDown", sc(0x51, true)),
          ("ArrowUp", sc(0x48, true)), ("ArrowDown", sc(0x50, true)), ("ArrowLeft", sc(0x4B, true)), ("ArrowRight", sc(0x4D, true)),
          ("NumpadDivide", sc(0x35, true)), ("IntlBackslash", sc(0x56, false)), ("IntlRo", sc(0x73, false))] {
          assert_eq!(scan_of(code), Some(s), "{code}");
      }
      assert_eq!(scan_of("TeclaQueNaoExiste"), None);
  }
  #[test] fn toda_tecla_de_um_teclado_comum_tem_entrada() {
      /* lista com os `code` das 104 teclas do padrão americano mais IntlBackslash, IntlRo e NumpadComma (ABNT2):
         for c in LISTA { assert!(scan_of(c).is_some(), "{c}"); } */
  }
  #[test] fn caractere_vai_como_texto() {
      for k in ["a", "A", "ç", "é", "ã", "1", "?", " "] {
          assert_eq!(classify(&ev("KeyX", k, ""), KeyMode::Mixed), KeyAction::Text { s: k.into(), altgr: false }, "{k}");
      }
      let solta = KeyEvent { down: false, ..ev("KeyA", "a", "") };
      assert_eq!(classify(&solta, KeyMode::Mixed), KeyAction::Ignore);
      assert_eq!(classify(&ev("Quote", "Dead", ""), KeyMode::Mixed), KeyAction::Ignore);
  }
  #[test] fn atalho_vai_como_tecla_pela_posicao() {
      assert_eq!(classify(&ev("KeyC", "c", "c"), KeyMode::Mixed), KeyAction::Key { scan: sc(0x2E, false), down: true });
      assert_eq!(classify(&ev("Tab", "Tab", "a"), KeyMode::Mixed), KeyAction::Key { scan: sc(0x0F, false), down: true });
      assert_eq!(classify(&ev("KeyR", "r", "m"), KeyMode::Mixed), KeyAction::Key { scan: sc(0x13, false), down: true });
      assert_eq!(classify(&ev("Enter", "Enter", ""), KeyMode::Mixed), KeyAction::Key { scan: sc(0x1C, false), down: true });
      assert_eq!(classify(&ev("KeyE", "e", "ca"), KeyMode::Mixed), KeyAction::Key { scan: sc(0x12, false), down: true }); // Ctrl+Alt de verdade
  }
  #[test] fn caractere_de_altgr_vai_como_texto() {
      assert_eq!(classify(&ev("KeyE", "é", "cag"), KeyMode::Mixed), KeyAction::Text { s: "é".into(), altgr: true });
      assert_eq!(classify(&ev("Comma", "ç", "cag"), KeyMode::Mixed), KeyAction::Text { s: "ç".into(), altgr: true });
  }
  #[test] fn modo_pela_posicao_nunca_manda_texto() {
      assert_eq!(classify(&ev("KeyA", "a", ""), KeyMode::PositionOnly), KeyAction::Key { scan: sc(0x1E, false), down: true });
      assert_eq!(classify(&ev("Quote", "Dead", ""), KeyMode::PositionOnly), KeyAction::Key { scan: sc(0x28, false), down: true });
  }

  // pressed.rs
  fn dn(code: u16, ext: bool) -> KeyAction { KeyAction::Key { scan: sc(code, ext), down: true } }
  fn up(code: u16, ext: bool) -> KeyAction { KeyAction::Key { scan: sc(code, ext), down: false } }
  fn iup(code: u16, ext: bool) -> Inject { Inject::Key { scan: sc(code, ext), down: false } }
  #[test] fn soltar_tudo_solta_teclas_e_botoes_e_so_uma_vez() {
      let mut p = Pressed::new();
      p.key(dn(0x1D, false)); p.key(dn(0x2A, false)); p.button(Button::Left, true);
      let solto = p.release_all();
      assert_eq!(solto.len(), 3);
      assert!(solto.contains(&iup(0x1D, false)) && solto.contains(&iup(0x2A, false))
              && solto.contains(&Inject::Button { b: Button::Left, down: false }));
      assert!(p.release_all().is_empty());
  }
  #[test] fn soltar_o_que_nao_esta_apertado_nao_gera_nada() {
      let mut p = Pressed::new();
      assert!(p.key(up(0x1D, false)).is_empty());
      assert!(p.button(Button::Right, false).is_empty());
  }
  #[test] fn repeticao_de_tecla_apertada_passa() {
      let mut p = Pressed::new();
      assert_eq!(p.key(dn(0x1E, false)).len(), 1);
      assert_eq!(p.key(dn(0x1E, false)).len(), 1);
      assert_eq!(p.release_all().len(), 1);
  }
  #[test] fn texto_de_altgr_solta_ctrl_e_alt_antes() {
      let mut p = Pressed::new();
      p.key(dn(0x1D, false)); p.key(dn(0x38, true));                   // o navegador manda Ctrl esquerdo + Alt direito
      let saida = p.key(KeyAction::Text { s: "é".into(), altgr: true });
      // primeiro o Alt, com o Ctrl ainda apertado (um Alt solto sozinho ativaria a barra de menus), depois o Ctrl, depois o texto
      assert_eq!(saida, vec![iup(0x38, true), iup(0x1D, false), Inject::Text("é".into())]);
      assert!(p.key(up(0x38, true)).is_empty() && p.key(up(0x1D, false)).is_empty());   // as solturas de verdade já não geram nada
  }
  #[test] fn texto_comum_nao_mexe_no_shift() {
      let mut p = Pressed::new(); p.key(dn(0x2A, false));
      assert_eq!(p.key(KeyAction::Text { s: "A".into(), altgr: false }), vec![Inject::Text("A".into())]);
  }
  ```

- [x] **Step 2: Rodar e ver falhar.**
- [x] **Step 3: Implementar** `keys.rs` (tabela estática) e `pressed.rs`.
- [x] **Step 4: Rodar e ver passar.** **Feito em 2026-12-11:** 37 testes no pacote (11 novos); nenhuma biblioteca nova; clippy e fmt limpos; `cargo test --workspace` com 90, 5, 13 e 37. Os valores dos testes batem com a tabela do G5.3 (AltGr chega com Ctrl e Alt marcados). Escolhas do agente:
  1. O teste `toda_tecla_de_um_teclado_comum_tem_entrada` ganhou a lista concreta das 107 teclas e confere também que nenhum código se repete.
  2. `Pause` é `0x45` e `NumLock` é `0x45` com o prefixo E0, como o Windows trata essas duas; conferir na Tarefa 10, à mão.
  3. `release_all` solta do último apertado para o primeiro, primeiro os botões do mouse e depois as teclas.
  4. **Para a Tarefa 12:** depois de um `Dead`, a página manda o texto do evento `input` e **não** manda o `keydown` da tecla seguinte como caractere; senão o caractere sairia duas vezes (`'f` e depois `f`).
- [x] **Step 5: Commit:** `feat(fase2): tabela de teclas, regra do AltGr e soltar tudo`.

---

### Task 6: "Nada de fila", ajuste de qualidade e tela parada

**Files:**
- Create: `crates/remdesk-host-core/src/pacing.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Produces:
  ```rust
  /// Guarda só o item mais recente. Quem captura põe; quem comprime tira.
  pub struct LatestSlot<T> { /* Option<T>, contador de pulados */ }
  impl<T> LatestSlot<T> { pub fn new() -> Self; pub fn put(&mut self, v: T); pub fn take(&mut self) -> Option<T>; pub fn skipped(&self) -> u64; }

  /// No máximo um quadro comprimido esperando a rede. Enquanto ele não escoa, nada novo é comprimido.
  pub struct SendGate { /* instante em que o quadro em voo foi entregue à conexão */ }
  impl SendGate { pub fn new() -> Self; pub fn can_encode(&self) -> bool;
                  pub fn on_handed(&mut self, now: Instant); pub fn on_drained(&mut self, now: Instant) -> Duration; }

  pub const MIN_KBPS: u32 = 1_000; pub const START_KBPS: u32 = 8_000; pub const MAX_KBPS: u32 = 30_000;
  pub struct RateController { /* taxa atual, quadros bons seguidos */ }
  impl RateController { pub fn new() -> Self; pub fn kbps(&self) -> u32;
                        pub fn on_drained(&mut self, drain: Duration, frame_interval: Duration) -> u32; }

  pub const IDLE_AFTER: Duration = Duration::from_millis(300);
  #[derive(Debug, PartialEq)] pub enum IdleStep { Nothing, SendRefine, Heartbeat }
  pub struct IdleTracker { /* último quadro novo, se o refinamento já foi, último sinal de vida */ }
  impl IdleTracker { pub fn new(now: Instant) -> Self; pub fn on_frame(&mut self, now: Instant); pub fn tick(&mut self, now: Instant) -> IdleStep; }
  ```

Regras (números do plano; a seção 16 do design deixa o ajuste a critério de quem constrói): o quadro levou mais que um intervalo de quadro para escoar → taxa × 0,7 (piso `MIN_KBPS`) e zera a contagem; levou até meio intervalo → conta um bom; 30 bons seguidos → taxa × 1,1 (teto `MAX_KBPS`) e zera. `IdleTracker::tick`: 300 ms sem quadro novo e refinamento ainda não enviado → `SendRefine` (uma vez por parada); senão, 1 s desde o último quadro ou sinal → `Heartbeat`; senão `Nothing`.

- [x] **Step 1: Escrever os testes que falham:**

  ```rust
  const MS: fn(u64) -> Duration = Duration::from_millis;
  #[test] fn so_o_mais_recente_fica_e_os_pulados_sao_contados() {
      let mut s = LatestSlot::new(); s.put(1); s.put(2); s.put(3);
      assert_eq!((s.take(), s.take(), s.skipped()), (Some(3), None, 2));
  }
  #[test] fn nao_comprime_enquanto_o_quadro_anterior_nao_escoou() {
      let t = Instant::now(); let mut g = SendGate::new();
      assert!(g.can_encode()); g.on_handed(t); assert!(!g.can_encode());
      assert_eq!(g.on_drained(t + MS(40)), MS(40)); assert!(g.can_encode());
  }
  #[test] fn rede_lenta_baixa_a_taxa_ate_o_piso() {
      let mut r = RateController::new(); assert_eq!(r.kbps(), 8_000);
      assert_eq!(r.on_drained(MS(40), MS(16)), 5_600);
      for _ in 0..20 { r.on_drained(MS(40), MS(16)); }
      assert_eq!(r.kbps(), MIN_KBPS);
  }
  #[test] fn trinta_quadros_bons_seguidos_sobem_a_taxa_ate_o_teto() {
      let mut r = RateController::new();
      for _ in 0..29 { assert_eq!(r.on_drained(MS(5), MS(16)), 8_000); }
      assert_eq!(r.on_drained(MS(5), MS(16)), 8_800);
      for _ in 0..30 * 20 { r.on_drained(MS(5), MS(16)); }
      assert_eq!(r.kbps(), MAX_KBPS);
  }
  #[test] fn quadro_mediano_nem_sobe_nem_desce_mas_zera_a_sequencia() {
      let mut r = RateController::new();
      for _ in 0..29 { r.on_drained(MS(5), MS(16)); }
      assert_eq!(r.on_drained(MS(12), MS(16)), 8_000);
      assert_eq!(r.on_drained(MS(5), MS(16)), 8_000);
  }
  #[test] fn tela_parada_manda_um_refinamento_e_depois_so_sinal_de_vida() {
      let t = Instant::now(); let mut i = IdleTracker::new(t); i.on_frame(t);
      assert_eq!(i.tick(t + MS(299)), IdleStep::Nothing);
      assert_eq!(i.tick(t + MS(300)), IdleStep::SendRefine);
      assert_eq!(i.tick(t + MS(600)), IdleStep::Nothing);
      assert_eq!(i.tick(t + MS(1_300)), IdleStep::Heartbeat);
      assert_eq!(i.tick(t + MS(1_400)), IdleStep::Nothing);
      assert_eq!(i.tick(t + MS(2_300)), IdleStep::Heartbeat);
      i.on_frame(t + MS(2_400));                                       // a tela voltou a mudar
      assert_eq!(i.tick(t + MS(2_700)), IdleStep::SendRefine);
  }
  ```

- [x] **Step 2: Rodar e ver falhar.**
- [x] **Step 3: Implementar** `pacing.rs`.
- [x] **Step 4: Rodar e ver passar.** **Feito em 2026-12-11:** 43 testes no pacote (6 novos); nenhuma biblioteca nova; clippy e fmt limpos; `cargo test --workspace` com 90, 5, 13 e 43. Escolha do agente: o envio do refinamento também conta como "sinal" para o relógio do sinal de vida (o próximo vem 1 s depois dele).
- [x] **Step 5: Commit:** `feat(fase2): nada de fila, ajuste de qualidade e tela parada`.

---

### Task 7: Mensagens, configuração, registro de acessos e espera pela rede

**Files:**
- Create: `crates/remdesk-host-core/src/proto.rs`, `src/config.rs`, `src/accesslog.rs`, `src/listen.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Produces:
  ```rust
  // proto.rs — texto (JSON, campo "t") para controle; binário para vídeo, refinamento e desenho do ponteiro
  #[derive(Debug, PartialEq, Deserialize)] #[serde(tag = "t", rename_all = "snake_case")]
  pub enum ClientMsg {
      MouseMove { x: u16, y: u16 }, MouseButton { b: Button, down: bool }, Wheel { dx: i32, dy: i32 },
      Key(KeyEvent), Text { s: String }, Blur, Monitor { id: u32 }, Keyframe,
      Action { a: ActionKind }, Ping { t0: f64 },
  }
  #[derive(Debug, PartialEq, Deserialize, Serialize)] #[serde(rename_all = "snake_case")] pub enum ActionKind { CtrlAltDel, Lock }
  #[derive(Debug, PartialEq, Serialize)] #[serde(rename_all = "snake_case")] pub enum ScreenKind { Desktop, Secure }
  #[derive(Debug, PartialEq, Serialize)] #[serde(tag = "t", rename_all = "snake_case")]
  pub enum ServerMsg {
      Hello { monitors: Vec<Monitor>, monitor: u32, screen: ScreenKind, ctrl_alt_del: bool, position_only: bool },
      VideoConfig { codec: String, w: u32, h: u32 }, Monitors { monitors: Vec<Monitor>, monitor: u32 },
      Screen { kind: ScreenKind, position_only: bool }, Cursor { x: u16, y: u16, visible: bool },
      Alive { ts_us: u64 }, Pong { t0: f64, ts_us: u64 }, TakenOver,
  }
  pub const MAX_TEXT_MSG: usize = 16 * 1024; pub const MAX_TEXT_CHARS: usize = 256;
  #[derive(Debug, PartialEq)] pub enum ProtoError { TooBig, Malformed }
  pub fn parse_client(text: &str) -> Result<ClientMsg, ProtoError>;
  pub fn video_frame(key: bool, capture_us: u64, annexb: &[u8]) -> Vec<u8>;      // [1, key, capture_us LE (8), dados]
  pub fn refine_frame(capture_us: u64, png: &[u8]) -> Vec<u8>;                   // [2, 0, capture_us LE (8), dados]
  pub fn cursor_shape(hot_x: u16, hot_y: u16, w: u16, h: u16, rgba: &[u8]) -> Vec<u8>;  // [3, 0, hot_x, hot_y, w, h (LE), dados]

  // config.rs
  #[derive(Clone, Debug, PartialEq, Deserialize)]
  pub struct HostConfig { pub name: String, pub owner_login: String,
                          #[serde(default = "default_port")] pub port: u16,        // 443
                          #[serde(default)] pub dev_loopback: bool }
  #[derive(Clone, Copy, PartialEq, Debug)] pub enum RunMode { Program, Service }
  #[derive(Debug, PartialEq)] pub enum ConfigError { Json(String), EmptyName, EmptyOwner }
  impl HostConfig { pub fn from_json(s: &str) -> Result<Self, ConfigError>;
                    pub fn dev_loopback_effective(&self, mode: RunMode) -> bool; }   // sempre false em Service

  // accesslog.rs — uma linha JSON por evento
  #[derive(Debug, PartialEq, Serialize, Deserialize)] #[serde(tag = "ev", rename_all = "snake_case")]
  pub enum AccessEvent { Connect { ts: u64, addr: String }, Disconnect { ts: u64, addr: String },
                         WrongPassword { ts: u64, addr: String }, Blocked { ts: u64, addr: String } }
  #[derive(Debug, PartialEq, Serialize)] pub struct LoginScreenInfo { pub last_access: Option<u64>, pub failed_since: u32 }
  pub fn line(ev: &AccessEvent) -> String;
  pub fn summarize(log: &str) -> LoginScreenInfo;        // linha estragada é pulada

  // listen.rs
  #[derive(Debug, PartialEq)] pub enum ListenStep { WaitTailscale, FetchCert, Bind(SocketAddr) }
  pub const RETRY_EVERY: Duration = Duration::from_secs(2);
  pub const CERT_RECHECK_EVERY: Duration = Duration::from_secs(12 * 3600);
  pub fn next_step(tailscale_v4: Option<Ipv4Addr>, cert_ready: bool, port: u16, dev_loopback: bool) -> ListenStep;
  ```

`next_step`: com `dev_loopback` → `Bind(127.0.0.1:8770)`, sempre. Sem endereço do Tailscale → `WaitTailscale` (quem chama tenta de novo em `RETRY_EVERY`, para sempre). Com endereço e sem certificado → `FetchCert`. Com os dois → `Bind(<endereço do Tailscale>:port)`. **Nunca devolve outro endereço.** A cada `CERT_RECHECK_EVERY` quem chama roda `tailscale cert` de novo (o Tailscale renova quando falta pouco) e recarrega o certificado se o arquivo mudou.

- [x] **Step 1: Escrever os testes que falham:**

  ```rust
  // proto.rs
  #[test] fn le_as_mensagens_da_pagina() {
      assert_eq!(parse_client(r#"{"t":"mouse_move","x":65535,"y":0}"#), Ok(ClientMsg::MouseMove { x: 65535, y: 0 }));
      assert_eq!(parse_client(r#"{"t":"mouse_button","b":"right","down":true}"#), Ok(ClientMsg::MouseButton { b: Button::Right, down: true }));
      assert_eq!(parse_client(r#"{"t":"action","a":"ctrl_alt_del"}"#), Ok(ClientMsg::Action { a: ActionKind::CtrlAltDel }));
      assert_eq!(parse_client(r#"{"t":"blur"}"#), Ok(ClientMsg::Blur));
      assert!(matches!(parse_client(r#"{"t":"key","code":"KeyA","key":"a","down":true,"ctrl":false,"alt":false,"meta":false,"altgr":false}"#), Ok(ClientMsg::Key(_))));
  }
  #[test] fn mensagem_ruim_e_erro_nunca_panico() {
      for s in ["", "{", "[]", r#"{"t":"nao_existe"}"#, r#"{"t":"mouse_move","x":70000,"y":0}"#, r#"{"t":"mouse_move"}"#] {
          assert_eq!(parse_client(s), Err(ProtoError::Malformed), "{s}");
      }
      assert_eq!(parse_client(&format!(r#"{{"t":"text","s":"{}"}}"#, "a".repeat(MAX_TEXT_CHARS + 1))), Err(ProtoError::Malformed));
      assert_eq!(parse_client(&" ".repeat(MAX_TEXT_MSG + 1)), Err(ProtoError::TooBig));
  }
  #[test] fn cabecalho_do_quadro_de_video() {
      let f = video_frame(true, 0x0102030405060708, &[9, 9]);
      assert_eq!(f, vec![1, 1, 8, 7, 6, 5, 4, 3, 2, 1, 9, 9]);
      assert_eq!(&refine_frame(1, &[7])[..2], &[2, 0]);
      assert_eq!(cursor_shape(1, 2, 3, 4, &[5]), vec![3, 0, 1, 0, 2, 0, 3, 0, 4, 0, 5]);
  }
  #[test] fn mensagens_do_desktop_saem_com_o_campo_t() {
      assert_eq!(serde_json::to_string(&ServerMsg::TakenOver).unwrap(), r#"{"t":"taken_over"}"#);
      assert!(serde_json::to_string(&ServerMsg::Alive { ts_us: 5 }).unwrap().contains(r#""t":"alive""#));
  }

  // config.rs
  #[test] fn le_config_com_padroes() {
      let c = HostConfig::from_json(r#"{"name":"pc.example.ts.net","owner_login":"dono@example.com"}"#).unwrap();
      assert_eq!((c.port, c.dev_loopback), (443, false));
  }
  #[test] fn recusa_config_sem_nome_ou_sem_dono() {
      assert_eq!(HostConfig::from_json(r#"{"name":"","owner_login":"dono@example.com"}"#), Err(ConfigError::EmptyName));
      assert_eq!(HostConfig::from_json(r#"{"name":"pc.example.ts.net","owner_login":" "}"#), Err(ConfigError::EmptyOwner));
      assert!(matches!(HostConfig::from_json("{"), Err(ConfigError::Json(_))));
  }
  #[test] fn o_servico_ignora_o_modo_de_desenvolvimento() {
      let c = HostConfig::from_json(r#"{"name":"pc.example.ts.net","owner_login":"dono@example.com","dev_loopback":true}"#).unwrap();
      assert!(c.dev_loopback_effective(RunMode::Program));
      assert!(!c.dev_loopback_effective(RunMode::Service));
  }

  // accesslog.rs
  #[test] fn ultimo_acesso_e_erros_desde_entao() {
      let a = |ev| line(&ev) + "\n"; let addr = || "100.64.0.7".to_string();
      let log = a(AccessEvent::WrongPassword { ts: 10, addr: addr() }) + &a(AccessEvent::Connect { ts: 20, addr: addr() })
              + &a(AccessEvent::Disconnect { ts: 30, addr: addr() }) + "linha estragada\n"
              + &a(AccessEvent::WrongPassword { ts: 40, addr: addr() }) + &a(AccessEvent::Blocked { ts: 41, addr: addr() })
              + &a(AccessEvent::WrongPassword { ts: 42, addr: addr() });
      assert_eq!(summarize(&log), LoginScreenInfo { last_access: Some(20), failed_since: 2 });
      assert_eq!(summarize(""), LoginScreenInfo { last_access: None, failed_since: 0 });
  }

  // listen.rs
  #[test] fn espera_o_tailscale_e_o_certificado_e_so_escuta_no_endereco_dele() {
      let ts: Ipv4Addr = "100.64.0.1".parse().unwrap();
      assert_eq!(next_step(None, false, 443, false), ListenStep::WaitTailscale);
      assert_eq!(next_step(None, true, 443, false), ListenStep::WaitTailscale);       // sem endereço, nem com certificado
      assert_eq!(next_step(Some(ts), false, 443, false), ListenStep::FetchCert);
      assert_eq!(next_step(Some(ts), true, 443, false), ListenStep::Bind("100.64.0.1:443".parse().unwrap()));
  }
  #[test] fn modo_de_desenvolvimento_so_escuta_no_loopback() {
      assert_eq!(next_step(Some("100.64.0.1".parse().unwrap()), true, 443, true), ListenStep::Bind("127.0.0.1:8770".parse().unwrap()));
      assert_eq!(next_step(None, false, 443, true), ListenStep::Bind("127.0.0.1:8770".parse().unwrap()));
  }
  ```

- [x] **Step 2: Rodar e ver falhar.**
- [x] **Step 3: Implementar** os quatro arquivos.
- [x] **Step 4: Rodar e ver passar.** `cargo test --workspace` → os testes da fase 1 (90, 5 e 13) continuam verdes. **Feito em 2026-12-11:** 53 testes no pacote (10 novos); nenhuma biblioteca nova; clippy e fmt limpos; `cargo test --workspace` com 90, 5, 13 e 53. Escolhas do agente: `ts` do registro de acessos é em segundos desde 1970; sem nenhum acesso registrado, `failed_since` conta todas as senhas erradas; a porta do modo de desenvolvimento ficou na constante `DEV_PORT`.
- [x] **Step 5: Commit:** `feat(fase2): mensagens, configuracao, registro de acessos e espera pela rede`.

---

### Task 8: O programa, o HTTPS e o login (esboço; depende de R7)

> **(G9.3)** R7 passou. Ver os ajustes 6, 7 e 8 do G9.3: sem regra de firewall própria (se o dono confirmar), `ring`, conferência do `WeakHostReceive` e espera sem limite pelo Tailscale.

**Files:** Create `crates/remdesk-host/Cargo.toml`, `src/main.rs`, `src/tailscale.rs`, `src/server.rs`.

**Interfaces:**
- Consumes: Tarefas 1, 2, 3 e 7.
- Produces:
  ```rust
  // tailscale.rs — chama "C:\Program Files\Tailscale\tailscale.exe" pelo caminho completo
  #[async_trait] pub trait Tailnet: Send + Sync {
      async fn own_v4(&self) -> Option<Ipv4Addr>;                     // `tailscale ip -4`
      async fn own_addrs(&self) -> Vec<IpAddr>;
      async fn whois(&self, peer: SocketAddr) -> Option<WhoIs>;       // `tailscale whois --json`
      async fn fetch_cert(&self, name: &str, cert: &Path, key: &Path) -> Result<(), String>;   // `tailscale cert`
  }
  // server.rs
  pub struct AppState { /* HostConfig, Arc<dyn Tailnet>, Mutex<LoginLimiter>, Mutex<SessionManager>, pasta de dados */ }
  pub fn router(state: AppState) -> Router;
  ```
  `remdesk run --config <arquivo> [--data-dir <pasta>]` e `remdesk set-password [--data-dir <pasta>]` (lê a senha duas vezes do console, sem eco; grava só o resumo). Rotas: `GET /` (página; cabeçalhos `Cache-Control: no-store`, `Content-Security-Policy: frame-ancestors 'none'`, `X-Frame-Options: DENY`), `GET /api/hello` (`LoginScreenInfo` e o nome da máquina), `POST /api/login`, `GET /api/session`.

> **Detalhamento (2026-12-11, antes de implementar).**
> - **HTTPS sem `axum-server`:** o mesmo desenho do protótipo, que funcionou no G3, no G5 e no G8. É um `axum::serve::Listener` próprio que aceita o TCP, liga o `TCP_NODELAY`, pergunta ao Tailscale quem é e recusa **antes do HTTPS** quem não for admitido. Depois faz o HTTPS com `tokio-rustls` e a `ServerConfig` montada com `builder_with_provider(ring)`. O `ConnectInfo<SocketAddr>` chega ao roteador. Conferir com `cargo tree -i aws-lc-sys` que o provedor padrão não entrou.
> - **O roteador confere tudo de novo, em toda rota** (é o que os testes com `oneshot` provam):
>   1. identidade (`whois` e `admit`); sem whois para o loopback e para o próprio desktop;
>   2. `Host`;
>   3. `Origin`: obrigatório em todo pedido que não seja `GET`/`HEAD` e na abertura do WebSocket.
>   O `DeviceId` vai como extensão do pedido.
> - **Endereço esperado:** fora do modo de desenvolvimento, `Host` = nome da máquina (porta 443 opcional) e `Origin` = `https://<nome>` (com `:porta` só se não for 443). No modo de desenvolvimento, `Host` = `127.0.0.1:8770` e `Origin` = `http://127.0.0.1:8770`.
> - **Login** (`POST /api/login`, JSON `{"password":"..."}`), nesta ordem:
>   1. identidade, `Host` e `Origin`;
>   2. o limite de tentativas: bloqueado dá `429` e uma linha `blocked`;
>   3. a senha, conferida com o Argon2 fora da thread do servidor (`spawn_blocking`), sem segurar trava durante a espera.
>   Os resultados:
>   - senha não definida ou arquivo estragado: `503`, e não conta como erro;
>   - senha errada: conta o erro e grava `wrong_password`; dá `401`, ou `429` quando esse erro bloqueia;
>   - senha certa: zera o contador do aparelho, sorteia um código de 32 bytes (64 letras hexadecimais) e abre a sessão. A sessão anterior é **derrubada de verdade**: a conexão dela recebe `taken_over` e é fechada.
> - **`GET /api/session`:** a página oferece os subprotocolos `remdesk` e `t.<código>`; o servidor confere o código e o aparelho **antes** de aceitar a abertura (`401` se falhar) e escolhe `remdesk`. Nesta tarefa a conexão só faz o ciclo de vida (ping e pong, `taken_over`, fechar); a tela vem na Tarefa 9. Registro: `connect` quando a conexão abre e `disconnect` quando fecha.
> - **Arquivos** (pasta de dados, `%LOCALAPPDATA%\RemDesk` por padrão):
>   - `senha.txt`: só o resumo;
>   - `acessos.log`;
>   - `cert\<nome>.crt` e `.key`.
> - **Certificado:** a cada 12 h, `tailscale cert` de novo e recarga se o arquivo mudou (o servidor escolhe o certificado por um `ResolvesServerCert` próprio).
> - **`set-password`:** sem eco quando a entrada é um console; quando a entrada é um cano (testes do agente, com senha de teste numa pasta de teste), lê duas linhas. Nunca pela linha de comando.
> - **`WeakHostReceive`:** lido pela API do Windows (`GetIpInterfaceTable`), não por texto de comando (o Windows está em português). Só escreve um aviso no registro, nunca impede de iniciar.
> - **Página mínima de senha** em `GET /` (a página de verdade é a Tarefa 12).

- [x] **Step 1: Testes primeiro**, com um `Tailnet` falso e `tower::ServiceExt::oneshot` (sem HTTPS, que fica na camada de baixo):
  - origem sem whois, de outro login, com tag, do próprio desktop ou do loopback → `403` em **qualquer** caminho, inclusive `GET /`;
  - `Host` diferente do nome configurado → `403`; `POST` sem `Origin` igual → `403`;
  - senha errada → `401` `{"error":"Senha incorreta."}` e uma linha `wrong_password` no registro; 5ª errada → `429` com `retry_after_secs: 60`; **senha certa durante o bloqueio → `429`**; outro aparelho com a senha certa → `200`;
  - senha não definida → `503` `{"error":"A senha do RemDesk ainda não foi definida neste desktop."}`; arquivo estragado → `503` com texto próprio; nunca `200`;
  - senha certa → `200` com o código da sessão; `GET /api/session` sem código, com código errado ou de outro aparelho → `401`; segundo login derruba o primeiro.
- [x] **Step 2: Implementar.** O código da sessão vai no cabeçalho `Sec-WebSocket-Protocol` da abertura do WebSocket, para a recusa acontecer antes de a conexão existir. `cargo add` de `rustls` com o provedor `ring` (sem o provedor padrão) e de `axum-server`; conferir a árvore de licenças e que o build não pede ferramenta nova. O laço de escuta segue `next_step` (Tarefa 7). Arquivos em `%LOCALAPPDATA%\RemDesk\` na etapa 1.
- [x] **Step 3: Conferir à mão** (modo de desenvolvimento, pasta de dados temporária e senha de teste aleatória de 20 caracteres, gerada na hora): login certo e errado em `http://127.0.0.1:8770/`; `Get-NetTCPConnection` mostra a escuta só em `127.0.0.1`. Sem o modo de desenvolvimento e com o Tailscale: a escuta só no endereço do Tailscale. **A regra de firewall do produto só é pedida na Tarefa 13.**
- [x] **Step 4: Commit.**
  **Feito em 2026-12-11:**
  - **Código:** pacote `crates/remdesk-host` (programa `remdesk`): `server.rs`, `tls.rs`, `tailscale.rs`, `winnet.rs`, `console.rs`, `main.rs` e a página mínima `assets/login.html`. O núcleo ganhou `SessionManager::accepts`, que confere o código sem mexer na sessão (com teste).
  - **Testes:** 12 no pacote. São os casos do Step 1, mais o modo de desenvolvimento, uma conexão de verdade (abre, responde ao ping e cai com `taken_over` num novo login) e o "só há endereço com o Tailscale conectado". `cargo test --workspace` passa com 90, 5, 13, 15 e 54; clippy e fmt limpos.
  - **Bibliotecas novas:** `rustls` e `tokio-rustls` (com `ring`, sem `aws-lc`, conferido com `cargo tree -i`), `async-trait`, `getrandom` e `windows`; nos testes, `tokio-tungstenite`, `futures-util` e `tower`. Nada GPL; nenhuma ferramenta nova.
  - **Conferido à mão no modo de desenvolvimento**, com pasta e senha de teste aleatórias na pasta temporária da sessão:
    - a escuta ficou só em `127.0.0.1:8770`;
    - senha errada mostrou "Senha incorreta." e contou no "Senhas erradas desde então";
    - a senha certa conectou (ida e volta de 0 a 1 ms);
    - uma segunda aba com a senha certa derrubou a primeira ("Outro aparelho assumiu a conexão.");
    - o registro de acessos ganhou `wrong_password`, `connect` e `disconnect`;
    - o `set-password` pela entrada redirecionada gravou só o resumo, recusou senha curta e recusou senhas diferentes.
  - **Achado e corrigido:** com o Tailscale desligado, o `tailscale ip -4` ainda devolve o endereço antigo, e o programa desistia ao tentar escutar nele (erro 10049). Agora o endereço vem do `tailscale status --json`, só com `BackendState` = `Running`, e erro ao escutar vira espera.
  - **Corrigido depois de uma revisão, com teste que falhou antes:** logins simultâneos do mesmo aparelho escapavam do limite (agora um espera o outro); o endereço de escuta sempre conta como o do próprio desktop. 15 testes no pacote.
  - **Para a Tarefa 9:** uma conexão que morre calada nunca se desliga, e os 300 s não começam a contar; o sinal de vida tem de fechar a conexão cuja página ficou muda.
  - **Modo de verdade, conferido às 18:34**, depois de o agente religar o Tailscale com o "pode religar" do dono (às 18:29 ele estava desligado de novo, `WantRunning: false`):
    - o programa pegou o certificado em 1 s e escutou **só em `100.111.150.85:443`**;
    - a página aberta deste desktop foi recusada antes do HTTPS (`OwnMachine`), como deve;
    - **no S25 a página abriu por HTTPS, sem aviso de certificado**, com "RemDesk · DESKTOP-AIR" e o campo de senha (print do dono). O HTTPS de ponta a ponta, com o `ring`, está provado.
  - O programa foi encerrado e a pasta de teste (certificado, configuração) foi apagada.

### Task 9: Captura, compressor, refinamento e ponteiro (esboço; depende de R5, R6, R8)

> **(G9.3)** R5 e R6 passaram, e o R8 foi resolvido por decisão do dono. Ver os ajustes 1, 2 e 3 do G9.3.

**Files:** Create `crates/remdesk-host/src/capture.rs`, `src/encode.rs`, `src/refine.rs`.

**Interfaces:**
- Produces:
  ```rust
  pub trait ScreenSource { fn layout(&self) -> Layout; fn select(&mut self, monitor: u32) -> Result<(), CaptureError>;
                           fn next(&mut self, wait: Duration) -> Result<Captured, CaptureError>; }   // Frame | PointerOnly | Nothing | Lost
  pub trait VideoEncoder { fn config(&self) -> (String /*codec*/, u32, u32); fn set_kbps(&mut self, kbps: u32);
                           fn force_keyframe(&mut self); fn encode(&mut self, frame: &Frame) -> Result<Encoded, EncodeError>; }
  pub fn refine_png(frame: &Frame) -> Vec<u8>;
  ```
> **Detalhamento (2026-12-11, antes de implementar).** Escopo: só as peças. A ligação com a conexão é a Tarefa 11, e a página é a Tarefa 12; por isso a conferência desta tarefa é por números.
> - **`h264.rs`** (puro): unidades do Annex B, "tem quadro completo" (tipo 5) e o texto do codec para o navegador (`avc1.PPCCLL`, do SPS).
> - **`pointer.rs`** (puro): o desenho do ponteiro do Windows em RGBA.
>   - **Colorido:** BGRA, vira RGBA.
>   - **Monocromático:** máscara E e máscara OU-exclusivo, com altura dobrada.
>   - **Colorido mascarado:** alfa 0 = cor; alfa 255 = OU-exclusivo.
>   - **Pontos de "inverter"** (é o caso do cursor de texto): ficam **pretos com um contorno branco de 1 ponto**, para aparecer em fundo claro e escuro.
>   - A posição do ponteiro que vai para a página é a **ponta** (posição do desenho + ponto quente), em pixels do monitor mostrado, de 0 a largura−1. Fica documentado em `proto.rs`.
> - **`refine.rs`** (puro): `refine_png(&Rgba)` gera PNG RGB 8 bits sem perda, compressão rápida. O teste confere a volta (decodificar dá os mesmos pontos).
> - **`capture.rs`:** `ScreenSource` e `DxgiSource` (Desktop Duplication).
>   - O identificador de cada monitor sai do nome do Windows (`\\.\DISPLAY2` → 2; função pura, com teste); principal é o que começa em (0,0).
>   - `next` devolve `Frame`, `PointerOnly`, `Nothing` ou `Lost`. A primeira entrega de uma captura nova é copiada mesmo quando o Windows diz "só o ponteiro" (G7). Quadro "novo" sem região alterada não conta como mudança (G1).
>   - `read_rgba` lê a última imagem.
>   - O processo se declara ciente da escala de cada monitor (Per-Monitor v2).
>   - O espaço de cor de cada monitor vai para o registro (HDR).
> - **`encode.rs`:** `VideoEncoder` e `MfEncoder`: H.264 da placa pelo Media Foundation, assíncrono, com a conversão BGRA → NV12 na placa. Ajustes do G1: baixa latência, CBR, nenhum quadro B, perfil High.
>   - `encode` entrega o quadro e espera a saída dele (até 100 ms).
>   - `config()` devolve o codec só depois do primeiro quadro completo.
>   - `set_kbps` muda a taxa com o compressor rodando; **conferir que o tamanho acompanha**. Se não acompanhar, recriar o compressor e registrar.
> - **`remdesk diag-video [--monitor N] [--seconds S]`:** captura e comprime só na memória, sem rede e sem gravar imagem.
>   - Mostra quadros, quadros completos, bytes por segundo antes e depois de baixar a taxa à metade, e os tipos de ponteiro vistos.
>   - Em cada parada da tela, compara o resumo SHA-256 dos pontos capturados com o do PNG decodificado.
>   - Mostra os monitores com o espaço de cor de cada um.

- [x] Escrever o código de novo dentro do pacote (o protótipo é referência de leitura, não é copiado inteiro). O processo se declara ciente da escala de cada monitor (DPI), para as medidas serem em pixels físicos. `Lost` (o Windows trocou de modo ou de ambiente) refaz a captura e relê o `Layout`. Um quadro por entrada, sem quadro B; um quadro completo a pedido e ao conectar.
- [x] **Conferência à mão** (em parte; o que falta está anotado abaixo): os dois monitores; mudar a resolução de um com o programa rodando; HDR, se algum monitor tiver (cores lavadas?); ponteiro de seta, mão, texto e escondido; vídeo protegido aparece preto (esperado).
  **Feito em 2026-12-11** (commits `27991df` e `6fd2f38`).
  - **Código:** `h264.rs`, `pointer.rs`, `refine.rs`, `capture.rs`, `encode.rs` e o comando `remdesk diag-video`. 25 testes no pacote; clippy limpo. Biblioteca nova: `png` 0.18.1 (MIT ou Apache).
  - **Medido com o `diag-video`** (só na memória, sem rede):
    - **monitores:** o 1 (`\\.\DISPLAY1`) tem 2560x1440 em (0,0) e é o principal; o 2 (`\\.\DISPLAY2`) tem 1920x1200 em **(−1920, −164)**; **os dois em SDR**;
    - **compressor:** "NVIDIA H.264 Encoder MFT", mediana de 5,7 ms (monitor 1) e 4,2 ms (monitor 2), nenhuma falha; codec `avc1.640033` (1) e `avc1.640032` (2);
    - **a taxa muda com o compressor rodando:** o quadro completo foi de 94 KB a 8000 kbit/s para 19 KB a 2000 kbit/s (lido de volta: 2000);
    - **imagem exata:** voltou idêntica depois do PNG (53 ms em 1920x1200). A tela nunca parou durante os testes (indicador do Claude no monitor 1; algo se mexe no monitor 2), então ela foi forçada no fim.
  - **Ponteiro, com o dono mexendo o mouse por 20 s:** 3667 posições, a ponta sempre dentro do monitor (de (1,0) a (2559,1439), nunca negativa), 31 trocas de desenho. **Todos os desenhos deste desktop chegam como coloridos de 41x39**, inclusive a mão e o cursor de texto; provavelmente o ponteiro do Windows está aumentado ou colorido. Os tipos monocromático e mascarado só têm os testes.
  - **Mudar a resolução com o programa rodando: passou (2026-12-11, 19:04 a 19:06, com o dono).** Capturando o monitor 2, o dono mudou-o para 1920x1080 e voltou para 1920x1200: nas duas vezes a captura caiu e se refez em menos de 1 s, já no tamanho novo, e o compressor foi recriado com o tamanho novo; nenhuma falha de compressão. Mudar o monitor 2 também derruba a captura do monitor 1, que se refaz igual. O `diag-video` agora avisa quando qualquer monitor muda de tamanho ou de lugar. Detalhe para a Tarefa 11: cada troca dá duas quedas seguidas (a primeira larga a captura, a segunda a refaz); o compressor só deve ser recriado quando a captura nova existe.
  - **Ficou sem conferir:**
    - vídeo protegido aparecendo preto;
    - HDR (nenhum monitor tem).


### Task 10: Injeção e energia (esboço; depende de R10)

> **(G9.3)** R10 passou (G6). Ver os ajustes 3 e 4 do G9.3. Um programa comum não injeta em janela aberta como administrador; isso só vale depois do serviço (etapa 2).

**Files:** Create `crates/remdesk-host/src/inject.rs`, `src/power.rs`.

**Detalhamento (2026-12-11, antes do código):**
- `inject.rs`, em duas partes:
  - **Pura, com teste:** `Ev` descreve cada evento do Windows:
    - tecla por código de varredura, com o prefixo estendido;
    - texto, uma unidade UTF-16 por vez, apertar e soltar;
    - mouse em posição absoluta na área que junta os monitores (`MOUSEEVENTF_VIRTUALDESK`, com `to_absolute` da Tarefa 4);
    - botões esquerdo, direito e do meio;
    - roda vertical e horizontal.
  - **Funções:** `events(&[Inject]) -> Vec<Ev>`, `mouse_to(layout, monitor, x, y) -> Option<Ev>` (monitor que não existe: nada) e `wheel(dx, dy) -> Vec<Ev>`.
  - **Do Windows:** `send(&[Ev]) -> (aceitos, enviados)`, por `SendInput`.
- **Unidade da roda (completa a Tarefa 7):** a página manda `dx` e `dy` em unidades da roda do Windows (120 por dente), com o sentido do navegador (`dy` positivo = rolar para baixo). O programa inverte o `dy` para o Windows e limita cada valor a ±1200 por mensagem.
- `power.rs`:
  - `Awake`: enquanto existe, pede ao Windows sistema e tela acordados (`PowerCreateRequest` com `PowerRequestSystemRequired` e `PowerRequestDisplayRequired`; não depende da thread). Ao sair, devolve. Não muda nenhuma configuração de energia.
  - `wake_display()`: move o mouse 1 ponto e volta (decisão do R8).
- `remdesk diag-input` (conferência à mão, só no desktop, sem rede), em quatro modos:
  - `--cantos`: leva o ponteiro aos quatro cantos de cada monitor, lê onde ele ficou e o devolve; nenhum clique.
  - `--texto`: depois de uma contagem de 10 s, digita na janela em foco a frase do G6, passando pelo mesmo caminho da página (`classify`, `Pressed`, `events`).
  - `--altgr`: imita o que o Chrome manda para um caractere de AltGr: Ctrl, Alt da direita e `KeyE` com `é`.
  - `--soltar`: aperta o Ctrl pela página imitada, simula a queda da conexão (`release_all`) e confere que o Windows vê o Ctrl solto.
- A ligação com a conexão é a Tarefa 11.

- [x] `pub fn inject(layout: &Layout, monitor: u32, what: &[Inject], moves: …)` com `SendInput`: texto como caractere Unicode, tecla pelo código de varredura, mouse em posição absoluta na área virtual (`to_absolute`, Tarefa 4), roda vertical e horizontal. `power.rs`: enquanto houver conexão, pede ao Windows sistema e tela acordados; ao desconectar, devolve. Não muda as configurações de energia.
- [x] **Conferência à mão** (em parte; ver abaixo): clique nos quatro cantos de cada monitor cai no pixel certo (com escala de 100% e com outra escala); a frase "ação, é, ã, ç, à" no Bloco de Notas; um caractere de AltGr no Bloco de Notas não ativa a barra de menus nem dispara atalho; maiúsculas com Shift; soltar tudo ao derrubar a conexão com o Ctrl apertado (aceite 9).
  **Feito em 2026-12-11** (`inject.rs`, `power.rs` e `remdesk diag-input`). 31 testes no pacote; clippy limpo; nenhuma biblioteca nova (só recursos a mais da `windows`).
  - **Conferido sem o dono:**
    - `--cantos`: quatro cantos e centro dos dois monitores, 0 posições diferentes, inclusive o monitor 2 com coordenadas negativas (de (−1920, −164) a (−1, 1035)); o ponteiro voltou ao lugar;
    - `--soltar`: o Ctrl apertado pela página imitada estava apertado para o Windows, e solto depois de `release_all`;
    - `--acordar`: o pedido de ficar acordado foi aceito e devolvido; o ponteiro andou 1 ponto e voltou.
  - **Conferido com o dono, no Bloco de Notas:**
    - `--texto`: chegou `ação, é, ã, ç, à — teste 123 Teste`, igual ao esperado, com o Shift apertado pela posição;
    - `--altgr` (o que o Chrome manda para AltGr+e): duas vezes saiu um `é` **sem marcar a barra de menus**, e nenhuma tecla ficou presa.
  - **Roda:** sobre esta conversa do Claude, que estava no fim, a rolagem para baixo não tinha para onde ir e a para cima subiu as mensagens. O sentido "para cima" está provado; o "para baixo" é o mesmo código com o sinal trocado.
  - **Não conferido:** outra escala de tela (o teste usou a escala atual de cada monitor); acordar monitores de fato dormindo (o R8 já tinha provado a técnica); programa aberto como administrador (só com o serviço, etapa 2).


### Task 11: A conexão de trabalho (esboço)

**Files:** Create `crates/remdesk-host/src/pipeline.rs`; Modify `src/server.rs`.

**Detalhamento (2026-12-11, antes do código):**
- **Os testes nunca mexem no desktop de verdade.** O `AppState` recebe um `Desk` (a captura e o compressor, o injetor e o pedido de tela acordada). O programa usa o real; os testes usam um falso.
- **Thread de vídeo própria** (`pipeline.rs`, `Video::step`, testável com relógio passado de fora):
  - a captura e o compressor nascem e vivem nela;
  - a imagem nova vai para o `LatestSlot`;
  - comprime só com o `SendGate` aberto e no máximo a 60 quadros por segundo;
  - cada envio é um lote que segura o portão até a escrita confirmar.
  - O primeiro lote leva `Hello`; o primeiro quadro de cada compressor vai precedido de `VideoConfig`.
  - Com `Lost`, o compressor só é recriado quando a captura nova existe.
  - `Keyframe` com a tela parada comprime de novo a última imagem.
  - O ponteiro vai como `Cursor`, com a ponta limitada ao monitor, e o desenho como binário. A mudança dos monitores vai como `Monitors`.
  - **Tela parada:** a imagem exata é lida na thread e o PNG é feito fora dela, na escrita. Ela é descartada se uma imagem nova chegou antes de sair. O tempo de saída dela não entra no `RateController`.
  - **Sinal de vida:** `Alive` a cada 1 s.
- **Conexão dividida em leitura e escrita:**
  - **Escrita:** recebe os lotes (fila de 1) e as respostas pequenas (fila de 8, descartando o excesso). Manda um Ping do WebSocket a cada 5 s; o navegador responde sozinho. Desiste se um envio não sair em 20 s.
  - **Leitura:** fecha se nada chegar em 15 s. Põe as entradas em ordem, por um caminho só (`classify`, `Pressed`, `inject`). A posição do mouse usa os monitores que a thread de vídeo mantém atualizados.
  - **Ao sair por qualquer caminho** (guarda com `Drop`: fim normal, queda, troca de aparelho): solta tudo o que a conexão apertou, para a thread de vídeo e devolve o pedido de tela acordada.
  - **Ao conectar:** pede tela acordada e acorda a tela (ponteiro 1 ponto, ida e volta).
- **Limite conhecido, para a Tarefa 13 (R11):** "o envio saiu" quer dizer que o Windows aceitou os bytes, não que chegaram ao navegador.
- **A página (Tarefa 12) manda também o próprio ping a cada poucos segundos.** O Pong do WebSocket fica atrás do que já está na fila da rede: numa rede lenta, uma imagem exata grande atrasaria o Pong além dos 15 s e derrubaria uma conexão boa. O ping da página sobe pelo outro sentido, que não fica preso.

- [x] Liga as peças: captura → `LatestSlot` → (se `SendGate::can_encode`) compressor → WebSocket; `RateController` ajusta a taxa; `IdleTracker` decide refinamento e sinal de vida; entrada da página → `parse_client` → `classify` → `Pressed` → injeção. `Blur`, queda da conexão e `TakenOver` chamam `release_all`. Troca de monitor: `select`, `VideoConfig` e quadro completo. Mudança de `Layout`: mensagem `Monitors`.
- [x] **Teste automático** com `ScreenSource`, `VideoEncoder` e injetor falsos: conexão lenta (o lado que lê não lê) → o compressor não é chamado de novo e `skipped` cresce, sem memória crescendo; conexão cai com tecla apertada → o injetor falso recebe as solturas; segundo aparelho → o primeiro recebe `taken_over` e fecha.
  **Feito em 2026-12-11** (`pipeline.rs` e a conexão de trabalho em `server.rs`).
  - **Testes:** 42 no pacote (eram 31).
    - 9 na thread de vídeo, com relógio passado de fora: primeiro lote com `Hello`, `VideoConfig` e quadro completo; portão fechado não comprime e guarda só a mais nova; teto de 60 quadros por segundo; queda da captura recria o compressor; tela parada manda a imagem exata sem mexer na taxa; rede lenta baixa a taxa; quadro completo com a tela parada; ponteiro dentro do monitor; troca de monitor.
    - 3 na conexão, pela rede de verdade em `127.0.0.1` e com o desktop falso: abre, responde e cai com um novo login; **tecla apertada é solta quando a conexão cai sem aviso**; **a página que não lê nada por 2 s não faz o programa comprimir de novo** (quadros de 2 MB: menos de 40 comprimidos, mais de 100 descartados).
    - Clippy limpo; `cargo test --workspace` com 90, 5, 13, 42 e 54. Biblioteca nova: `futures-util` (MIT ou Apache; já vinha com o `axum`).
  - **Conferido à mão (modo de desenvolvimento, desktop de verdade, só contando mensagens, nenhuma imagem guardada, sem mouse nem teclado):**
    - chegaram, nesta ordem, `hello` (monitores 1: 2560x1440 e 2: 1920x1200), `cursor`, o desenho do ponteiro, `video_config` (`avc1.640033`, 2560x1440) e os quadros;
    - pedir o monitor 2 trouxe `monitors` e um `video_config` novo (`avc1.640032`, 1920x1200);
    - pedir quadro completo trouxe um;
    - **a conexão continuou aberta por 24 s com a página calada** (o Ping do WebSocket a mantém; o limite é 15 s sem nada chegar);
    - cerca de 30 quadros por segundo e 37,6 MB em 34 s (perto dos 8.000 kbit/s iniciais);
    - o registro de acessos gravou `connect` e `disconnect`.
  - **Correções depois da revisão (2026-12-11), cada uma com um teste que falhou antes:**
    - o tempo de compressão contava como rede lenta; agora o portão marca a saída depois da compressão (`o_tempo_de_compressao_nao_conta_como_rede_lenta`);
    - quando o monitor mostrado sumia, o mouse continuava apontando para ele; agora a conexão segue a mesma regra da captura e avisa `Monitors` (`monitor_que_some_passa_para_o_principal`);
    - se a captura não abrisse na hora (a conexão anterior ainda a segurava), a conexão nova ficava sem vídeo para sempre; agora ela tenta de novo sozinha, e a troca de aparelho manda a conexão antiga largar a captura antes de qualquer espera (`captura_que_ainda_nao_abriu_nao_impede_a_conexao`);
    - a conexão calada agora tem teste: com o limite encurtado, ela é fechada e solta o Ctrl (`conexao_calada_e_fechada_e_solta_o_que_apertou`).
    46 testes no pacote; clippy limpo.
  - **Troca de aparelho com a captura de verdade:** com a primeira conexão recebendo vídeo, um segundo login abriu outra. A primeira recebeu `taken_over` e fechou; a segunda recebeu `hello`, `video_config` e o primeiro quadro 127 ms depois de abrir.
  - **Não conferido:** a imagem exata com a tela de verdade parada (os monitores não param enquanto o agente trabalha); o desenho da tela na página (Tarefa 12).


### Task 12: A página (esboço; depende de R6 e R9)

> **(G9.3)** R9 passou no Chrome. Ver os ajustes 4 e 5 do G9.3: tecla morta, Edge a testar, modos 125% e 150%.

**Files:** Create `crates/remdesk-host/assets/index.html` (um arquivo só, sem bibliotecas, embutido com `include_str!`).

**Detalhamento (2026-12-11, antes do código):**
- `index.html` substitui a página mínima da Tarefa 8 (`login.html` sai). Nada vem da internet: letras do próprio sistema, sem bibliotecas.
- **Visual (a critério de quem constrói, seção 7):** a tela do desktop é a protagonista e o resto fica quieto. Tons de grafite e uma barra fina em cima. Uma luz de estado na barra, como a luz do gabinete da página da fase 1: verde com contato, âmbar piscando sem contato. Em tela cheia a barra se esconde e volta quando o ponteiro encosta no alto da tela (o dono prefere "tamanho real" em tela cheia, com os textos escondidos, G5).
- **Vídeo:**
  - WebCodecs desenhando num `canvas` do tamanho nativo do monitor;
  - a imagem exata (PNG) por cima, se não chegou quadro mais novo;
  - erro do decodificador: recomeça e pede quadro completo.
- **Tamanho** (menu `⋯`): "Ajustado à janela", "Tamanho real" (1 ponto do desktop = 1 ponto da tela do notebook), "Ampliar 125%" e "Ampliar 150%". A escolha fica guardada no navegador.
- **Ponteiro:** o do próprio notebook, com o desenho do desktop na escala em que a imagem está; some quando o desktop o esconde. No celular, desenhado por cima, na posição que o desktop informa.
- **Teclado:**
  - a página manda os fatos de cada tecla (Tarefa 5);
  - depois de uma tecla morta, deixa o navegador compor num campo escondido e manda o texto do evento `input` (ajuste 4 do G9.3);
  - no celular, o teclado do aparelho escreve nesse mesmo campo.
- **Mouse e toque:**
  - posição em fração do monitor mostrado e roda em unidades do Windows (120 por dente);
  - toque é clique, toque longo (0,55 s) é botão direito, dois dedos rolam.
- **Conexão:**
  - ping da página a cada 2 s (Tarefa 11);
  - "Sem contato com o desktop." depois de 3 s sem nada chegar, com a imagem esmaecida;
  - reconecta sozinha a cada 2 s com o código da sessão (só na memória) por até 300 s, e depois pede a senha;
  - "Outro aparelho assumiu a conexão." não reconecta.
- **Diagnóstico** (menu `⋯`): atraso (metade da ida e volta do ping, mais a mediana de captura até a tela, com o relógio acertado pelo ping), quadros por segundo e uso de internet.
- **Bloquear** passa a funcionar (`LockWorkStation`). Ctrl+Alt+Del só aparece quando o programa disser que existe (Tarefa 16).

Textos exatos (seção 7): título `RemDesk · {nome}`; `Senha`; botão `Conectar`; `Último acesso: {data e hora}`; `{n} tentativas erradas desde então.`; `Senha incorreta.`; `Muitas tentativas. Tente de novo em {N} s.`; `Sem contato com o desktop.` (3 s sem notícia; a última imagem fica esmaecida); `Outro aparelho assumiu a conexão.`; barra com `Monitor {n} ▾`, `Ctrl+Alt+Del` (só se `ctrl_alt_del`), `Bloquear`, `Tela cheia` e `⋯` (tamanho real ou ajustado; diagnóstico com atraso, quadros por segundo e uso de internet; no celular, abrir o teclado).

- [x] **Teste automático:** `GET /` devolve a página com esses textos e os cabeçalhos da Tarefa 8.
- [x] Implementar: WebCodecs em `canvas`; refinamento por cima do último quadro; ponteiro do próprio notebook com o desenho do desktop (no celular, desenhado por cima); tela cheia com captura de teclas (Chrome e Edge); atalhos que o G5.3 mostrou que não chegam viram botões; toque (toque é clique, toque longo é botão direito, dois dedos é a roda); reconexão sozinha com o código da sessão por até 300 s; atraso medido como a seção 9 define.
- [ ] **A lógica da página não tem teste automático.** Lista de conferência à mão, a repetir sempre que a página mudar:
  1. Senha errada, senha certa, bloqueio com a contagem regressiva.
  2. A imagem aparece em até 2 s; com a tela parada, o texto fica igual ao do monitor em até 1 s.
  3. Tamanho real e ajustado; o clique cai no lugar nos dois modos e nos dois monitores.
  4. O ponteiro muda de desenho (seta, mão, texto) e some quando o programa o esconde.
  5. Tirar o foco com Ctrl apertado; voltar; o Ctrl não ficou preso no desktop.
  6. Derrubar o programa: "Sem contato com o desktop." em até 5 s, imagem esmaecida; religar: a página reconecta sozinha.
  7. Abrir em uma segunda aba com a senha: a primeira mostra "Outro aparelho assumiu a conexão." e **não** reconecta.
  8. Recarregar a página pede a senha de novo.
  9. Tela cheia: Alt+Tab, Esc e os atalhos do navegador vão para o desktop; fora dela, ficam no notebook.
  10. O painel de diagnóstico bate com um relógio de milissegundos na tela: em uma captura de tela com o relógio de verdade e a cópia dele na página lado a lado, a diferença fica perto do atraso que o painel mostra.
  11. Largura de celular: barra, teclado, toque e toque longo.
  12. A página dentro de uma moldura de outro site não abre.
  **Feito em 2026-12-11** (commit `98b56d9` e o das correções do celular). 48 testes no pacote, entre eles `pagina_tem_os_textos_da_secao_7` (também confere que nada vem da internet) e `botao_bloquear_bloqueia`.
  - **Conferido no navegador embutido** (modo de desenvolvimento, desktop de verdade, sem mouse nem teclado):
    - itens 1 (senha errada e certa), 2 (imagem, 30 quadros por segundo e 4 a 12 ms no próprio PC), 6 (sem contato em menos de 4 s com a imagem esmaecida; a conexão que cai volta sozinha), 7 (a primeira mostra "Outro aparelho assumiu a conexão." e não reconecta) e 8;
    - a troca de monitor e os quatro tamanhos.
    - **Escolha do agente:** quando o programa reinicia, a sessão some (seção 8.6). A página percebe e pede a senha na hora, em vez de tentar por 300 s.
  - **Conferido pelo dono no S25, pelo 5G, com o programa de verdade e uma senha temporária** (o dono pediu; a senha ficou numa pasta à parte e foi apagada no fim):
    - a imagem apareceu "na hora" e a tela cheia funcionou;
    - toque e toque longo (o menu do botão direito do Windows abriu e fechou, várias vezes);
    - **diagnóstico pelo 5G: atraso de 46 ms (comando 12 + imagem 35), 30 quadros por segundo, 8,2 Mbit/s.**
  - **Corrigido depois do primeiro teste no S25:**
    - o teclado do celular não escrevia, porque ele monta a palavra antes de entregá-la; agora a página espera o fim da composição, e o Apagar funciona (um campo escondido guarda dois espaços);
    - a imagem era pequena demais para acertar o toque; agora a pinça amplia e, com a imagem ampliada, um dedo arrasta a vista;
    - com a imagem maior que a janela, o lado esquerdo ficava fora da rolagem; agora não fica.
    Depois disso o dono ampliou, tocou na caixa de pesquisa do Windows e digitou `ação` pelo teclado do celular, e chegou.
  - **Conferido pelo dono no notebook (`msi`), em 2026-12-11 das 21:26 às 22:00, no mesmo Wi-Fi e pelo Tailscale, com outra senha temporária (apagada no fim):**
    - Chrome: a imagem apareceu "instantânea"; o dono digitou mensagens ao Claude do desktop pelo RemDesk;
    - item 3: em "Ampliar 150%", clique no lugar em coisas pequenas; a roda pelo touchpad (dois dedos) rola a janela do desktop;
    - item 4: o ponteiro vira a mão sobre links e o "I" sobre texto;
    - item 5: Ctrl apertado, foco fora, solto lá fora: depois só saiu "a", sem atalho;
    - item 9: em tela cheia, Alt+Tab trocou a janela do desktop;
    - item 10: diagnóstico com 9 ms (comando 1 + imagem 8), 38 quadros por segundo; os relógios do desktop (na imagem) e do notebook mostravam o mesmo minuto;
    - **teclas mortas (G5.3):** `'a` → á, `'f` → 'f, `~a` → ã, `'c` → ç, `"u` → ü (o apóstrofo não some mais);
    - **Edge:** imagem, tela cheia com Alt+Tab e `ação` no Bloco de Notas, tudo certo.
  - **Corrigido no teste do notebook: o Print Screen não chegava ao desktop.** O Windows só avisa o navegador quando a tecla é solta; agora a página manda apertar e soltar nessa hora, e o menu ⋯ ganhou "Print Screen no desktop" (com ele o Screenpresso do desktop abriu). O teclado virtual do Windows aberto pelo dono no desktop não pôde ser fechado pelo agente (o Windows recusou: "Acesso negado").
  - **Visto pelo dono e não repetido:** ao mudar a escala do monitor 1 para 125% com a conexão aberta, ele "perdeu o controle" por um momento; na segunda tentativa funcionou. O registro do programa não mostra erro. Fica para observar.
  - **Não conferido:** a roda com dois dedos no celular.
  - **Falta, no notebook:** itens 3 (clique no lugar, nos tamanhos e monitores), 4 (desenho do ponteiro), 5 (Ctrl preso ao tirar o foco), 9 (teclas em tela cheia), 10 (diagnóstico contra um relógio), a tabela de teclas mortas do G5.3 e o Edge. O item 12 está no teste automático (cabeçalhos). Dois dedos para rolar não foi testado no celular. **O botão "Bloquear" não deve ser usado antes do serviço (etapa 2):** o programa comum não mostra a tela de bloqueio, e não daria para desbloquear de longe.


### Task 13: Aceite da etapa 1 (depende de R11)

> **(G9.3)** O Step 2 só cria a regra de firewall se o dono não confirmar o ajuste 6 do G9.3, ou se um teste mostrar que ela faz falta. A senha do dono continua sendo definida por ele.

- [x] **Step 1:** `cargo test --workspace` e `cargo clippy --workspace -- -D warnings` (aceite 12). **2026-12-11:** testes 90, 5, 13, 69 e 61, todos verdes. O clippy dos dois pacotes da fase 2 está limpo; o do projeto inteiro falha só no aviso antigo de `wol.rs:32` (fase 1), que ficou sem corrigir até o aceite de sete dias do S22.
- [x] **Step 2 (regra de firewall): não feito, pelo ajuste 6 do G9.3** (o dono confirmou; as `Tailscale-In` bastaram em todos os testes). A senha do dono continua para ele definir (roteiro do Step 4).
- [ ] ~~**Step 2: [AUTORIZAÇÃO] Regra de firewall do produto:**~~ porta 443, só na interface do Tailscale, só para o `remdesk.exe`. O dono define a senha dele com `remdesk set-password`, no terminal dele, sem o agente olhar. Lembrá-lo de não salvar essa senha no navegador (seção 10).
- [x] **Step 3: O agente confere** os aceites 3 (as duas primeiras frases), 4, 5, 7, 9 e 10 da seção 13, no modo de desenvolvimento e, o que precisa de outro aparelho, guiando o dono. **2026-12-11:**
  - **3:** com o programa no modo de verdade, `192.168.31.200:443` e `127.0.0.1:443` recusam a conexão (o `curl` sai com código 7); aberta deste desktop pelo nome, a conexão é recusada antes do HTTPS (`OwnMachine` no registro).
  - **4:** pelo teste `quinta_errada_bloqueia_e_a_senha_certa_nao_passa_no_bloqueio`, que passa pelo roteador de verdade: a 5ª errada bloqueia 60 s, a senha certa do mesmo aparelho é recusada no bloqueio e outro aparelho entra.
  - **5 e 10:** conferidos no navegador embutido na Tarefa 12.
  - **7 e 9:** conferidos pelo dono no notebook na Tarefa 12 (clique no lugar nos dois monitores; o Ctrl não fica preso).
  - **Feitos pelo dono na Tarefa 12, antes do roteiro:** 1 (notebook no Wi-Fi: 9 ms), 8 (acentos no Bloco de Notas e no Claude), 11 (S25 pelo 5G: 46 ms).
- [x] **Step 4 (feito com o dono em 2026-12-11, das 22:06 às 22:20, com a senha definitiva dele, definida por ele no terminal):**
  - **3, última frase:** com o Tailscale desligado no aparelho, a página não abre; ligado, abre.
  - **6:** cronômetro do Windows rodando, aba fechada por uns 2 minutos, senha de novo: o cronômetro continuou e a tela estava como ficou.
  - **2 e R11:** notebook no roteador do S25, pelo 5G (fraco dentro de casa). `tailscale ping desktop-air`: caminho **direto** (pelo IP da internet de casa), 29 ms. Diagnóstico: **atraso de 55 ms (comando 27 + imagem 28)**, dentro do limite de 80 ms mais os 29 ms da rede; 10,4 Mbit/s; 2 quadros por segundo com a tela quase parada (só digitação; o vídeo só manda o que muda). **O dono:** "está bem rápido de navegar… nem dá pra sentir diferença do wifi… praticamente instantâneo". O R11 passou.
- [ ] ~~**Step 4: Entregar ao dono o roteiro**~~ dos aceites 1, 2, 3 (aparelho com o Tailscale desligado), 6, 8 e 11, e do **R11** (notebook no 4G/5G; ler o painel; `tailscale ping desktop-air` diz se o caminho é direto). **Se o R11 falhar:** ajustar qualidade e resolução; se for retransmissão, investigar a rede.
- [ ] **Step 5: Registrar no `AGENTS.md`** e commitar. O dono confirma o começo da etapa 2.

---

## Etapa 2 — serviço do Windows

**Depende de R1, R2, R3 e R4 terem passado.** Se algum falhou e o dono escolheu o login automático, esta etapa é trocada por um plano novo, menor, e as tarefas abaixo não são feitas. Esboço; detalhado no G9.3 e de novo depois da Tarefa 13.

### Task 14: Serviço e ajudante

> **(G9.3)** R1 a R4 passaram: a etapa 2 continua de pé. Ver os ajustes 8 e 9 do G9.3.

**Files:** Create `crates/remdesk-host-core/src/ipc.rs` (enquadramento, lógica pura), `crates/remdesk-host/src/ipc.rs` (o lado do serviço), `src/helper.rs` (o ajudante), `src/service.rs` (canal do Windows, vigia, entrada do serviço). Modify `src/main.rs` (comandos `service`, `helper` e `run --split`; registro em arquivo) e `src/server.rs` (relógio comum aos processos).

**Detalhado e adiantado em 2026-12-11**, a pedido do dono ("pode adiantar"), antes do aceite da etapa 1 (Tarefa 13) e sem instalar nada.

- [x] O **serviço** (conta do sistema) fica com a rede, a senha, o limite e a sessão: é o mesmo `router` da Tarefa 8, com `RunMode::Service` (o modo de desenvolvimento é ignorado). O **ajudante** é o mesmo executável (`remdesk helper --pipe <nome> --server-pid <n> [--log <arquivo>]`) e fica com a captura, o compressor e a injeção (Tarefas 9 e 10). A divisão fica atrás do `Desk` da Tarefa 11: o serviço usa o `RemoteDesk`, que repassa tudo ao ajudante; `server.rs` e `index.html` não mudaram.
- [x] Os dois conversam por um named pipe com nome sorteado, que **só a conta do sistema abre** (`D:P(A;;GA;;;SY)`), primeira instância exclusiva e sem clientes de rede. O serviço só aceita o processo que o vigia acabou de ligar (número do processo conferido), e o ajudante só segue se do outro lado estiver o processo que o ligou. A permissão vem do modo, nunca de uma opção: só a entrada do serviço cria o canal da conta do sistema; o `run --split` (teste sem serviço) cria o canal só da conta de quem rodou. **Teste automático** do enquadramento na lógica pura (quadro cortado, grande demais, tipo desconhecido, conteúdo errado: erro, nunca pânico nem memória reservada à toa).
- [x] O que não atravessa processo foi refeito: a imagem exata vira PNG no ajudante (fora da thread de vídeo, descartada se a tela mudou); a confirmação de lote é carimbada pelo ajudante ao chegar; os monitores vão antes do primeiro lote; **o relógio passou a ser o do Windows (`QueryPerformanceCounter`), comum aos dois processos**, para o atraso da página continuar certo.
- [x] Ajudante que morre: o vigia liga outro e a conexão com a página **não cai** (aceite 16). Cada ajudante tem um número que só cresce; um lote do anterior que ainda estava na página não abre o portão do novo; o lote pela metade é jogado fora; o novo recebe "começar", o monitor escolhido e o pedido de tela acordada, e solta as teclas que o anterior deixou apertadas. Canal fechado: o ajudante solta o que apertou, para o vídeo, devolve a tela acordada e sai. Uma conexão antiga que para não para a nova.
- [x] Conferir a árvore de licenças depois do `cargo add windows-service`: `windows-service` 0.8.1 e `widestring` 1.2.1, MIT ou Apache-2.0; nada GPL.
- [x] **Revisão (advisor) e correções, cada uma com teste que falhou antes:** rodada (`epoch`) no "começar" e no fim de cada lote, para um lote da conexão antiga não chegar à nova numa troca de aparelho (`troca_de_aparelho_nao_mistura_o_video_da_conexao_antiga`); o "Parar" vale em qualquer ponto, com 5 s para as conexões fecharem (`parar_vale_mesmo_esperando_o_tailscale`, `parar_deixa_fechar_com_calma`); o canal tenta de novo se não abrir uma ponta; o vigia espera 2 a 30 s se o ajudante morre logo ao ligar (`ajudante_que_morre_ao_ligar_nao_vira_um_laco`).
- [ ] **Não provado (precisa do serviço instalado, Tarefa 17):** a entrada do serviço (`remdesk service`), o "Parar" do Windows de verdade, o lançamento do ajudante na sessão da tela com a conta do sistema (`CreateProcessAsUser`, o caminho do G7 e do G8) e a troca de sessão (login, saída da conta). O código existe e compila; o vigia tem teste com lançador falso.

**Testes:** 7 no núcleo (`ipc`) e 16 no programa (9 em `ipc.rs`, 5 em `service.rs`, 2 em `main.rs`), entre eles `ajudante_novo_entra_sem_derrubar_a_conexao_e_solta_as_teclas`, `confirmacao_do_lote_antigo_nao_abre_o_portao_do_ajudante_novo` (falhou antes da correção: o número do ajudante repetia), `canal_recusa_quem_o_vigia_nao_ligou_e_aceita_o_esperado` e `vigia_liga_outro_ajudante_quando_morre_ou_a_sessao_muda`.

**Conferido à mão em 2026-12-11** com `remdesk run --split` no modo de desenvolvimento (senha de teste aleatória, apagada depois), no navegador embutido: imagem pelo canal, 2 monitores, atraso de 8 ms e 41 quadros por segundo; matando o ajudante, o vigia ligou outro em cerca de 1 s, a página ficou na mesma conexão e a imagem voltou; matando o programa principal, o ajudante saiu sozinho; segundo login com o primeiro vendo a tela: a primeira aba mostrou "Outro aparelho assumiu a conexão." e a segunda recebeu a tela.

### Task 15: Troca de ambiente (login, UAC, bloqueio)

> **(G9.3)** Ver o ajuste 10 do G9.3. `position_only` vai `true` nas telas seguras.

**Files:** Create `crates/remdesk-host/src/desktop.rs`. Modify `helper.rs`, `pipeline.rs` (`View.secure`, `Desk::input_desktop`, `hello` com a tela), `server.rs` (modo das teclas), `ipc.rs` e `remdesk-host-core/src/ipc.rs` (a tela segura vai junto dos monitores) e `assets/index.html` (aviso na barra).

**Feita em 2026-12-11 (código e testes), a pedido do dono ("pode seguir"), sem instalar nada.**

- [x] O ajudante olha o ambiente à vista a cada 250 ms; quando ele muda (área de trabalho, tela de login ou de bloqueio com o PIN, UAC), o vídeo recomeça no ambiente novo, na mesma rodada, e a página recebe um `hello` novo com `screen` e `position_only`. A captura e o compressor nascem numa thread posta no ambiente à vista (`SetThreadDesktop`, como no G7). Teste: `troca_de_ambiente_recomeca_o_video_e_avisa_a_pagina` (o `hello` seguro chega em menos de 3 s; falhou sem a troca).
- [x] Mouse e teclado saem por uma thread presa ao ambiente à vista (`DesktopThread`), que se muda antes de cada envio; o "acordar a tela" também. Teste: `esta_conta_ve_a_area_de_trabalho_comum`.
- [x] Nas telas seguras, `position_only` vai `true`: as teclas vão pela posição (vale o layout do desktop, Estados Unidos Internacional, o mesmo do notebook) e a barra da página mostra "Tela de senha: o teclado é o do desktop.". Texto pronto (teclado do celular, acentos) continua indo como texto: no G7 os números do PIN chegaram dos dois jeitos. Teste: `na_tela_segura_a_letra_vai_pela_posicao` (falhou sem a mudança).
- [x] **Revisão (advisor), com correções:** na troca de ambiente, a confirmação de um lote do vídeo antigo liberava um lote a mais no vídeo novo (dois na rede para o resto da conexão); agora o ajudante conta os lotes devidos pelo vídeo trocado e engole essas confirmações (`confirmacao_do_video_antigo_nao_vale_para_o_video_novo_do_ambiente`, falhou antes). O "Bloquear" sai pela mesma fila das teclas, depois do "soltar". O `diag-input --cantos` e `--soltar` passaram a usar o caminho novo: conferido neste desktop, 0 posições diferentes três vezes nos dois monitores e o Ctrl solto.
- [ ] **Não provado (precisa do serviço instalado, Tarefa 17):** a captura e o mouse de verdade na tela de login, no PIN e na UAC pelo produto (o caminho foi provado pelo protótipo no G7 e no G8). A "cortina" do relógio se levanta com um clique ou uma tecla vindos da página; não há código especial para ela.

**Conferido à mão em 2026-12-11** no modo dividido (`run --split`), só com imagem: a captura nasceu no ambiente `Default`, a imagem chegou e o aviso de tela segura ficou escondido.

> **Para a Tarefa 17 conferir:** quanto tempo a imagem leva para voltar depois de um Win+L (no G7 o `Winlogon` apareceu por 0,6 s e sumiu: com a leitura a cada 250 ms, isso pode dar dois recomeços seguidos), e o `LockWorkStation` a partir do ajudante da conta do sistema.

### Task 16: Ctrl+Alt+Del e "Bloquear"

**Files:** Create `crates/remdesk-host/src/sas.rs`.

- [ ] Antes de escrever: conferir na documentação da Microsoft a regra da função `SendSAS` e da política `SoftwareSASGeneration` (seção 8.2 diz que isso não foi confirmado na página oficial).
- [ ] **[AUTORIZAÇÃO]** para ligar a política (só para serviços), **se o dono quiser o botão**. Sem ela, `ctrl_alt_del` vai `false` e o botão não aparece. "Bloquear" bloqueia a sessão a partir do ajudante.

### Task 17: Instalar e desinstalar

> **(G9.3)** Ver os ajustes 6 e 11 do G9.3: sem regra de firewall, se o dono confirmar.

**Files:** Create `crates/remdesk-host/src/install.rs`.

- [ ] `remdesk install` e `remdesk uninstall`, rodados como administrador. Instalar: copia o programa para `C:\Program Files\RemDesk\`; cria `C:\ProgramData\RemDesk\` legível só pelo sistema e por administradores (resumo da senha, chave do certificado, registro); grava o login do dono lido do Tailscale, **mostrando-o para o dono confirmar**; cria o serviço com início automático e reinício se cair (caminho entre aspas); cria a regra de firewall (porta 443, interface do Tailscale, este programa). Desinstalar desfaz tudo isso. A senha do serviço é definida pelo dono com `remdesk set-password`, elevado.
- [ ] **[AUTORIZAÇÃO]** Texto a pedir: "Instalar agora o serviço do RemDesk neste desktop (inicia com o Windows, conta do sistema, regra de firewall na interface do Tailscale)?" Remover antes a regra da Tarefa 13.
- [ ] **Conferir o aceite 19:** depois de `uninstall`, `sc.exe query RemDesk` não acha o serviço, as duas pastas não existem e `Get-NetFirewallRule` não lista a regra.

### Task 18: Aceite da etapa 2, revisão e entrega

- [x] **Step 1:** testes e `clippy`. Apagar `prototipos/fase2/` e o `exclude` do `Cargo.toml`. **Feito em 2026-12-11, 23:15:** protótipo apagado (do repositório e a pasta de compilação), `exclude` retirado; `cargo test -p remdesk-host -p remdesk-host-core` com 72 e 61; clippy e fmt limpos nos dois pacotes.
- [x] **Step 2: Uma revisão independente do ramo inteiro** contra o design (a única da fase 2; regra do dono), com atenção à seção 10: o serviço não pode virar caminho para outra conta do Windows. Correções aplicadas aqui, com teste, sem nova rodada. **Feita em 2026-12-11:** "com correções"; 1 crítico e 4 importantes corrigidos no commit `02832df`, com teste; 11 menores anotados (ver `AGENTS.md`, Tarefa 18).
- [ ] **Step 3: Passar o bastão no `AGENTS.md` e entregar ao dono o roteiro** dos aceites 13 a 18 (todos reiniciam, travam ou saem da conta). O aceite 18 são três dias: anotar o início e o que ler no fim (registro do programa e histórico de serviços do Windows).
- [ ] **Step 4: Perguntar ao dono como juntar o ramo ao `main`** (habilidade `superpowers:finishing-a-development-branch` no Claude Code).

---

## Etapa 3 — o S22

**Não começa antes de 2026-12-17, 13:35, nem antes de o aceite 6 da fase 1 ser lido e julgado** (procedimento em "Próximos passos" do `AGENTS.md`). Pode correr em paralelo com as etapas 1 e 2, em sessão própria.

### Task 19: O ataque funciona hoje?

- [ ] É a prova do G4 apontada para o S22 (seção 8.7), com o notebook no Wi-Fi de casa e o Tailscale desligado, e com as mesmas **[AUTORIZAÇÕES]** e os mesmos comandos de desfazer: (a) rota para `100.69.211.78` passando por `192.168.31.245` e `curl.exe -m 5 http://100.69.211.78:8765/api/status`; (b) o mesmo com o endereço do S25 como origem; em cada uma, também o pedido de ligar com `X-RemDesk: 1`. Controle: pelo IP do Wi-Fi a resposta continua `403` (o pacote chega). Ler o registro do agente pelo `adb`. Só manda conexões; não reinstala nem reinicia nada.
- [ ] **Registrar o resultado.** Ele decide a Tarefa 20.

### Task 20: Correção do filtro de acesso

**Files:** Modify `crates/remdesk-agent/src/access.rs`, `src/http.rs`, `android/…/AgentService.kt` (e o que a técnica pedir).

- [ ] **Se o ataque funcionou:** escolher a técnica com o resultado na mão (o que conta é por qual rede a conexão entrou; seção 8.7) e **mostrar a escolha ao dono antes de construir**. Teste primeiro: a regra nova, em função pura, recusa a conexão que entrou pelo Wi-Fi mesmo com origem na faixa do Tailscale.
- [ ] **Se não funcionou:** a correção se resume a uma defesa a mais e ao registro da prova; o dono decide se quer a defesa.
- [ ] Nos dois casos: S22 sem Tailscale não atende ninguém, e a notificação e a tela dizem isso (teste Kotlin do texto).

### Task 21: Campo "endereço de controle" e link "Conectar"

**Files:** Modify `crates/remdesk-agent/src/config.rs`, `src/agent.rs`, `assets/index.html`; `android/…/ConfigStore.kt`, `MachineForm.kt`, `MainActivity.kt`, `res/layout/dialog_machine.xml`.

- [ ] **Testes primeiro.** Rust: `MachineConfig` aceita `control_url` ausente (arquivos antigos continuam valendo) e só aceita endereço começando com `https://`; `/api/status` devolve o campo; a página contém `Conectar`. Kotlin: `MachineForm.isValidControlUrl` (vazio é válido; `http://` e texto solto, não), ida e volta no `ConfigStore`, e um `machines.json` antigo, sem o campo, continua lendo.
- [ ] A página mostra o link só com o campo preenchido e a máquina "ligado". A sonda continua por ping.

### Task 22: Reinstalar no S22 e aceite da etapa 3

- [ ] **[AUTORIZAÇÃO]** para reinstalar o app no S22. Depois: o agente voltou sozinho, o vigia está armado, a lista de máquinas continua lá.
- [ ] **Aceites 20 e 21** (dono, guiado): o link abre a página do desktop; pelo Tailscale abre e liga; pelo Wi-Fi de casa recusa; a prova da Tarefa 19 repetida não abre nem liga.
- [ ] `cargo test --workspace` e `android\gradlew.bat -p android testDebugUnitTest`. Registrar no `AGENTS.md`.
