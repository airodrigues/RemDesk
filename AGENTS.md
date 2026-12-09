# RemDesk — contexto para agentes

Este arquivo é a memória do projeto. Qualquer agente (Claude Code, ChatGPT/Codex, Antigravity ou outro) deve **ler este arquivo antes de começar** e **atualizá-lo antes de terminar** cada sessão de trabalho.

## Regras para qualquer agente

1. **Fale com o dono em português.**
2. **Mantenha este arquivo atualizado sempre.** Ao fim de cada sessão, atualize as seções "Estado atual", "Próximos passos" e "Registro de decisões". Se uma decisão mudar, corrija o texto antigo em vez de deixar duas versões.
3. **O RustDesk é só referência de funcionalidade.** Nenhum código dele pode ser copiado (licença AGPL-3.0). Todo o código do RemDesk é escrito do zero.
4. **Nada é construído sem o design aprovado pelo dono.** Fluxo: conversa → design escrito → aprovação → plano de implementação → código com testes.
5. **Peça autorização antes de instalar qualquer coisa** no computador do dono ou de mudar configurações do sistema.
6. **Economize o crédito do dono:** implemente direto, tarefa por tarefa, sem delegar a subagentes. Sessões curtas, uma por assunto.
7. **Escreva para o dono em linguagem simples**, explicando termos técnicos quando aparecerem.

## O que é o projeto

O RemDesk é um software de acesso remoto escrito em Rust, com as mesmas funcionalidades do RustDesk (https://github.com/rustdesk/rustdesk), feito do zero.

O cenário que move o projeto: um Android antigo fica em casa, ligado na tomada. De fora de casa, o dono aciona esse aparelho para **ligar o desktop** e depois **usa o desktop remotamente** pelo RemDesk.

O acesso é feito tanto por computador quanto pelo Galaxy S25 Ultra do dono. O lado que controla pode ser uma página no navegador.

## Fases

| Fase | O que entrega | Situação |
|---|---|---|
| 1 | Ligar o desktop de fora de casa | Design e plano aprovados em 2026-12-08; Tarefas 1 a 5 de 10 concluídas; todos os riscos de aparelho (R1 a R4, R7, R8) validados em 2026-12-09; próxima é a Tarefa 6 |
| 2 | Ver a tela e controlar mouse e teclado | Não iniciada |
| Depois | Som, arquivos, área de transferência | Não iniciada |
| Depois | Demais funcionalidades do RustDesk | Não iniciada |

Cada fase tem seu próprio documento de design e seu próprio plano.

## Estado atual (atualizado em 2026-12-09)

- **Execução do plano em andamento**, no ramo `fase1-ligar` (o `main` só tem documentação). Repositório sem remoto.
- **Progresso das tarefas do plano** (`docs/superpowers/plans/2026-12-08-remdesk-fase1-ligar-remotamente.md`, confirmado pelo dono em 2026-12-08):
  - Tarefa 1 (MacAddr e pacote mágico): **concluída**.
  - Tarefa 2 (sonda por ping): **concluída**.
  - **Portão A:** o ping (A2) passou. O teste de ligar com um app pronto (A1) foi **substituído, com o aval do dono em 2026-12-09, pelo botão "Enviar pacote" do nosso app de teste** (passo 9 da Tarefa 3).
  - Tarefa 3 (esqueleto no Android): **concluída em 2026-12-09.** O app de teste `com.remdesk.agent` ("RemDesk (teste)") está instalado no S22. Resultados:
    - **R3 validado:** um app Android recebe conexões vindas pelo Tailscale. Do desktop, `http://galaxy-s22:8765/` abriu e o app viu a origem `100.111.150.85`; pelo IPv6 do Tailscale viu `fd7a:115c:a1e0::...`. **O dono repetiu do S25 Ultra fora do Wi-Fi e abriu, com origem `100...`** (depois de religar o Tailscale do S25, que tinha caído; ver pendências).
    - **R8 validado:** o ping feito de dentro do app (sem root) respondeu para o desktop e não respondeu para `192.0.2.1`.
    - **R1, R2 e R4 validados pelo dono em 2026-12-09:** com o Tailscale conectado no S22, o botão "Enviar pacote" ligou o desktop (o dono relatou que "absolutamente tudo funcionou" no roteiro: desktop suspenso e desktop desligado). O pacote sai pelo Wi-Fi com a VPN ligada só amarrando o soquete ao IP do Wi-Fi; **não foi preciso o `android_setsocknetwork`**, então `WolRoute` fica como está. Ainda não testado: ligar depois de uma queda de energia (R6), que é teste de aceite do fim da fase.
  - Tarefa 4 (estado de uma máquina, `crates/remdesk-agent/src/machine.rs`): **concluída em 2026-12-09.** É a regra que decide se a máquina está desligada, ligando, ligada ou "não ligou" (3 minutos sem resposta). É lógica pura, sem rede; quem chama informa o instante e o resultado da sonda. Decisão registrada: se a máquina responder depois de já ter dado "não ligou", ela passa a "ligada", mas o registro do último comando continua como "tempo esgotado" (o plano não dizia; ver o Registro de decisões).
  - Tarefa 5 (configuração e regras de acesso, `config.rs` e `access.rs`): **concluída em 2026-12-09.** `config.rs` lê e valida a configuração em JSON (porta, rede e lista de máquinas; mensagens de erro em português). `access.rs` decide quem pode falar com o agente: só origem do Tailscale (IPv4 `100.64.0.0/10` e IPv6 `fd7a:115c:a1e0::/48`), e confere os cabeçalhos `Host` e `Origin`. **O achado da Tarefa 3 já está tratado e testado:** `is_tailscale` e `source_allowed` aplicam `to_canonical()` por dentro, então o endereço `::ffff:a.b.c.d` que o Android entrega é avaliado como IPv4. O núcleo tem 52 testes passando.
  - Tarefas 6 a 10: pendentes. A condição do dono para seguir (validar no aparelho antes de construir o resto) está cumprida; a próxima é a Tarefa 6.
- **Como conferir:** `cargo test --workspace` na raiz.
- **Instalado neste desktop em 2026-12-09, com autorização do dono:** alvo `aarch64-linux-android` do Rust, `cargo-ndk` 4.1.2 e o NDK do Android `30.0.16248370` (em `%LOCALAPPDATA%\Android\Sdk\ndk\30.0.16248370`). Para compilar para o Android é preciso definir `ANDROID_NDK_HOME` apontando para essa pasta, só na sessão do terminal. **Conferido:** `cargo ndk -t arm64-v8a build -p remdesk-agent` compila o núcleo para o Android. A biblioteca `.so` e o APK também são gerados sem erro.
- **Licença do código: não definida.** O dono ainda não escolheu; não declarar licença nos `Cargo.toml` sem perguntar.
- **Como executar o plano em qualquer agente:** seguir as tarefas na ordem, um passo por vez, escrevendo o teste antes do código e marcando as caixas no arquivo. As menções a "superpowers" no cabeçalho e no último passo do plano são habilidades do Claude Code; em outro agente, ignorá-las e, no fim, perguntar ao dono como juntar o ramo ao `main`.
- **Execução:** nativa (o próprio agente implementa, tarefa por tarefa), por regra do dono. As Tarefas 6 e 7 são só Rust e não dependem do aparelho; as Tarefas 8 a 10 precisam do S22 alcançável pelo `adb` (cabo ou depuração por Wi-Fi).
- **Depuração por Wi-Fi com o S22 funcionando (2026-12-09).** Este desktop está pareado com o S22 e conectou com `adb connect 192.168.31.245:34101`. A porta muda cada vez que a depuração sem fio é religada (ela se desliga quando o aparelho reinicia ou troca de Wi-Fi): para achar a porta atual, rodar `adb mdns services` e procurar a linha `_adb-tls-connect` do aparelho `adb-RXCW105W9NF`. O pareamento não precisa ser refeito. O S25 Ultra (`192.168.31.67`) também anuncia depuração sem fio, mas não é alvo: não conectar nele.
- **Medido no S22 em 2026-12-09:** modelo SM-S901E, Android 15 (API 35), One UI 7.0, `arm64-v8a`. Bloqueio de tela desativado, tempo limite de tela em 30 s, "permanecer ativo" desligado, Tailscale fora da economia de bateria e com VPN sempre ativada.
- **Risco R7 validado:** `ping` do S22 para `192.168.31.200` respondeu (3 de 3) pelo shell de depuração; de dentro do app também (R8, acima).
- **Como compilar e instalar o app no S22:** `android\gradlew.bat -p android assembleDebug` (roda o `cargo ndk` sozinho e gera `android/app/build/outputs/apk/debug/app-debug.apk`) e depois `adb -s <ip:porta> install -r <apk>`. Usar `-s` porque o S22 aparece duas vezes na lista do `adb`. Para abrir o app já com os campos preenchidos e o servidor ligado: `adb shell am start -S -n com.remdesk.agent/.MainActivity --es ip <IP> --es mac <MAC> --ez serve true`.
- **Versões fixadas no projeto Android:** Gradle 8.14.3 (wrapper), Android Gradle Plugin 8.13.2, Kotlin 2.2.21, `jni` 0.22.4, `axum` 0.8.9. A tela de teste não usa bibliotecas AndroidX.
- **Achados técnicos da Tarefa 3, para as Tarefas 5, 6 e 8:**
  - A biblioteca `jni` 0.22 mudou a API: as funções nativas recebem `EnvUnowned` e usam `with_env(...).resolve::<ThrowRuntimeExAndDefault>()`; `jboolean` é `bool`. O plano foi escrito pensando na API antiga; seguir o modelo de `crates/remdesk-agent-jni/src/lib.rs`.
  - No Android, escutar em `[::]:8765` atende IPv4 e IPv6 de uma vez, e abrir `0.0.0.0:8765` junto falharia. O servidor tenta `[::]` e só cai para `0.0.0.0` se der erro. Conexões IPv4 chegam como `::ffff:a.b.c.d`: **usar `IpAddr::to_canonical()` antes de aplicar o filtro de origem do Tailscale** (Tarefa 5/6).
  - Para achar o IP do Wi-Fi no Kotlin, percorrer todas as redes e pegar a que tem transporte Wi-Fi; a "rede ativa" é a VPN do Tailscale.
- **`adb` fica em** `%LOCALAPPDATA%\Android\Sdk\platform-tools\adb.exe` (não está no PATH).
- **Design da fase 1 aprovado pelo dono em 2026-12-08:** `docs/superpowers/specs/2026-12-08-remdesk-fase1-ligar-remotamente-design.md`.
- **Revisão independente concluída** sem perguntas pendentes. Cinco ajustes de uma segunda revisão já foram aplicados ao documento: filtro de origem para IPv4 e IPv6 do Tailscale; sonda por ping tratada como risco não testado (R7 e R8); bloqueio de tela do S22 como decisão do dono; testes que desligam o desktop marcados como feitos pelo dono; fase 1 declarada sem alerta.
- **As decisões da seção 13 do design foram aprovadas junto com o documento.** O dono confirmou explicitamente que o desktop a ligar é o mesmo de desenvolvimento; por isso os testes que desligam a máquina são feitos por ele.
- **Contexto de segurança física informado pelo dono:** mora sozinho, só a família visita de vez em quando, e não vê problema em o desktop e o S22 ficarem fisicamente acessíveis.
- **Questão em aberto para a fase 2: login automático do Windows.** O dono perguntou se será necessário. A fase 1 não precisa. Na fase 2 a alternativa é o programa do desktop rodar como serviço e mostrar a tela de login. Detalhes na seção 16 do design da fase 1; decidir no design da fase 2. O contexto de segurança física abaixo pesa a favor do login automático.

## Próximos passos

1. Tarefa 6 do plano (`Agent` e a interface HTTP), no ramo `fase1-ligar`, com teste antes do código. Ela junta as peças prontas: `MachineState` (Tarefa 4), `AgentConfig` e as funções de `access` (Tarefa 5). Seguir o achado da Tarefa 3 sobre escutar em `[::]` no Android. Vai precisar de dependências novas (`axum` já está fixado em 0.8.9 no projeto), adicionadas com `cargo add`.
2. Depois as Tarefas 7 a 10, uma por vez. O app de teste e a ponte `spike*` são provisórios e saem nas Tarefas 8 e 9.

### Pendências do dono

- **BIOS:** ajustada pelo dono em 2026-12-08 e confirmada em 2026-12-09: o desktop liga pela rede.
- **Tailscale do S25 Ultra caiu sozinho em 2026-12-09** (o ícone da VPN sumiu, provavelmente ao sair do Wi-Fi; a causa não foi investigada). Sem ele o S25 não alcança `http://galaxy-s22:8765/`. Sugerido ao dono: no S25, ligar "VPN sempre ativada" para o Tailscale (sem "Bloquear conexões sem VPN") e pôr o app em bateria "Não restrito", como no S22. Se voltar a cair mesmo assim, investigar.
- **Tailscale, conferido em 2026-12-08 com `tailscale status` neste desktop:** o desktop (`desktop-air`, `100.111.150.85`) e o S22 (`galaxy-s22`, `100.69.211.78`) estão na mesma rede e se falam (ping pelo Tailscale respondeu, com caminho direto pela rede de casa). O MagicDNS está ligado, então o endereço do agente será `http://galaxy-s22:8765`. A chave do S22 já está sem expiração. O S25 Ultra entrou na rede em seguida (`s25-ultra-de-alexandre`, `100.99.115.48`): **os três aparelhos estão na mesma rede do Tailscale.**
- **Dúvida do dono já esclarecida (2026-12-09):** o S22 serve só para ligar o desktop. Ele precisa do Tailscale porque é ele quem recebe o comando vindo de fora e é nele que mora a página com o botão "Ligar". O cabo USB é só para instalar o app durante o desenvolvimento. Na fase 2, a tela vai direto entre o aparelho que controla e o desktop, sem passar pelo S22.
- **S22 pronto do lado do Tailscale (conferido pelo `adb` em 2026-12-09):** VPN sempre ativada ligada para o Tailscale, "Bloquear conexões sem VPN" desligado, app fora da economia de bateria, bloqueio de tela removido.
- **Como isso foi feito, caso precise repetir:** a One UI só abre os ajustes de VPN do Tailscale (a engrenagem) se o aparelho tiver PIN, padrão ou senha. O dono pôs um PIN temporário, ligou a VPN sempre ativada e tirou o PIN; o ajuste sobreviveu. Para conferir: `adb shell settings get secure always_on_vpn_app` deve devolver `com.tailscale.ipn`. Ainda não foi testado se o Tailscale volta sozinho depois de reiniciar o S22; isso é o teste de aceite 4 do plano. Para a fase 2, desativar também a expiração da chave do desktop (hoje expira em 2027-06-07).
- **S22:** tudo configurado em 2026-12-09 (carga limitada a 80%, sem bloqueio de tela, tela apagando em 30 s, Tailscale sempre ativo, depuração por Wi-Fi pareada). Nada pendente no aparelho.
- **Testes que desligam o desktop** (seção 12 do design) são feitos pelo dono, porque o desktop é a máquina onde o agente de IA trabalha.
- **Roteador:** reservar o IP `192.168.31.200` para o desktop.

## Registro de decisões

| Data | Decisão | Quem decidiu | Motivo |
|---|---|---|---|
| 2026-12-08 | Código escrito do zero; RustDesk só como referência | Dono | Não quer copiar código |
| 2026-12-08 | Começar pela parte de ligar remotamente | Dono | É a peça que o RustDesk não tem |
| 2026-12-08 | Fase 2 é tela, mouse e teclado; som, arquivos e área de transferência ficam para depois | Dono | Escopo inicial enxuto |
| 2026-12-08 | O lado que controla pode ser uma página no navegador | Dono | Serve para computador e para o S25 Ultra sem instalar nada |
| 2026-12-08 | O Android que fica em casa é o Galaxy S22 | Dono | É o aparelho antigo mais inteiro |
| 2026-12-08 | A conexão de fora para dentro de casa usa Tailscale | Dono | Uso pessoal, menos código, nada exposto na internet. Antes ele havia escolhido servidor próprio; a Cloudflare foi a primeira recomendação do agente |
| 2026-12-08 | O bloqueio de tela do S22 será removido | Dono | Para o aparelho voltar a funcionar sozinho depois de reiniciar |
| 2026-12-08 | O desktop a ser ligado é o mesmo de desenvolvimento (Windows 11, ASUS B550M) | Dono | Confirmação explícita |
| 2026-12-08 | Design da fase 1 aprovado | Dono | — |
| 2026-12-08 | O agente do S22 é app nativo: núcleo em Rust e casca mínima em Kotlin | Agente, aprovado pelo dono junto com o design | Uma página não envia o pacote de ligar nem fica viva em segundo plano |
| 2026-12-08 | Plano de implementação da fase 1 confirmado; execução nativa | Dono | — |
| 2026-12-08 | Esperar os testes do Portão A antes de adiantar as Tarefas 4 a 7 | Dono | Preferiu não construir antes de validar o aparelho |
| 2026-12-09 | Construir o app de teste da Tarefa 3 antes do teste com app pronto; o botão "Enviar pacote" substituiu o item A1 do Portão A | Dono, por sugestão do agente | O S22 já estava conectado e as ferramentas instaladas; o teste foi feito pelo próprio app e passou |
| 2026-12-09 | Máquina que responde depois de já ter dado "não ligou" passa a "ligada", mas o último comando continua registrado como "tempo esgotado" | Agente; confirmada pelo dono em 2026-12-09 | Nem o plano nem o design diziam; a resposta veio fora do prazo daquele pedido. Para mudar: `on_probe` em `machine.rs` e o teste `falhou_continua_falhou_ate_responder_ou_novo_pedido` |
| 2026-12-09 | O cabeçalho `Host` com nome sem ponto é aceito sempre, inclusive `localhost` com a chave de teste desligada | Agente, seguindo a regra do plano | O plano aceita "nome sem ponto" (nome curto do Tailscale); o filtro de origem continua barrando quem não vem do Tailscale |

As demais propostas do agente, aprovadas pelo dono junto com o design, estão na seção 13 do design.

## O que foi descoberto

### Sobre o RustDesk (lido em 2026-12-08, versão 1.5.5)

- **Estrutura:** um espaço de trabalho Cargo com bibliotecas internas: `hbb_common` (configuração e rede), `scrap` (captura de tela e codecs de vídeo), `enigo` (controle de mouse e teclado), `clipboard`, `virtual_display`, entre outras. A interface é em Flutter. Um repositório separado, `rustdesk-server`, apresenta os aparelhos um ao outro e repassa o tráfego.
- **Ligar pela rede:** `src/lan.rs`, função `send_wol`, envia o pacote mágico a partir do próprio aparelho que controla. Só funciona dentro da mesma rede local.
- **Licença:** AGPL-3.0.

### Sobre o desktop do dono (medido em 2026-12-08)

- Windows 11 Pro. Placa-mãe ASUS TUF GAMING B550M-PLUS WIFI II, BIOS 3636.
- Rede com fio: Realtek Gaming 2.5GbE, MAC `58-11-22-4B-38-6C`, IP `192.168.31.200` por DHCP, máscara /24. O perfil da rede no Windows é Público.
- "Wake on Magic Packet" e "Shutdown Wake-On-Lan" ligados no driver. Inicialização Rápida desligada. A placa está autorizada a acordar a máquina.
- Regra de resposta a ping (eco ICMPv4) ativa no perfil Público; testada a partir do S22 em 2026-12-09 e responde.
- O link de rede está em 100 Mbps, embora a placa seja de 2.5 Gbps. Provável cabo ou porta do roteador. Não afeta a fase 1.
- Este desktop é tanto a máquina de desenvolvimento quanto a máquina a ser ligada remotamente (confirmado pelo dono).

### Ferramentas de desenvolvimento neste desktop

- **Instaladas:** Rust 1.100.1 (alvos `x86_64-pc-windows-msvc` e `aarch64-linux-android`), `cargo-ndk` 4.1.2, Flutter (`D:\src\flutter`), Java 21, Node, git, gh, SDK do Android em `%LOCALAPPDATA%\Android\Sdk` (plataformas 33 e 36, build-tools, platform-tools, NDK 30.0.16248370).
- O `adb` existe no SDK mas não está no PATH.
- **Gradle:** não está no PATH e não há Android Studio. Há distribuições em cache em `%USERPROFILE%\.gradle\wrapper\dists` (8.13 e 8.14.3), usadas pelo plano para gerar o wrapper.

### Aparelhos do dono

- **Controle:** Galaxy S25 Ultra (Android 17, Tailscale instalado) e computadores.
- **Fica em casa:** Galaxy S22, com depuração USB e Tailscale instalado. No Wi-Fi de casa tinha o IP `192.168.31.245` em 2026-12-08, na mesma rede do desktop. Em 2026-12-08 estava no **Android 15 com One UI 7.0**, com as atualizações pausadas pelo dono; pode subir de versão depois. Conferir a versão no aparelho antes de fixar as regras de serviço em segundo plano.
- **Outros antigos disponíveis:** Galaxy S10+, S20 FE e S23 Ultra (tela com defeito).

### Custos e limites conferidos na documentação (2026-12-08)

Registrados caso a escolha de conexão seja reaberta.

- **Cloudflare:** Durable Objects existem no plano gratuito (100.000 pedidos por dia; 13.000 GB-s de duração por dia). Uma conexão sempre aberta só cabe no gratuito com o modo de hibernação de WebSocket; não foi confirmado se o kit de Rust da Cloudflare suporta esse modo. O serviço de repasse de vídeo (TURN) dá 1.000 GB grátis por mês.
- **Tailscale:** plano pessoal gratuito; limites atuais a confirmar na criação da conta.

## Onde ficam as coisas

| Caminho | Conteúdo |
|---|---|
| `AGENTS.md` | Este arquivo |
| `CLAUDE.md` | Só aponta para este arquivo, para o Claude Code lê-lo |
| `docs/superpowers/specs/` | Documentos de design, um por fase |
| `docs/superpowers/plans/` | Planos de implementação, um por fase |
| `crates/remdesk-agent/` | Núcleo em Rust (pacote de ligar, sonda por ping, estado da máquina, configuração, regras de acesso) |
| `crates/remdesk-agent-jni/` | Ponte entre o núcleo e o app Android (provisória até a Tarefa 8) |
| `android/` | Projeto do app Android (tela de teste provisória até a Tarefa 9) |
