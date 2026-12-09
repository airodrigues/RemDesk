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
| 1 | Ligar o desktop de fora de casa | Design e plano aprovados em 2026-12-08; Tarefas 1 a 7 de 10 concluídas; todos os riscos de aparelho (R1 a R4, R7, R8) validados em 2026-12-09; próxima é a Tarefa 8 |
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
  - Tarefa 5 (configuração e regras de acesso, `config.rs` e `access.rs`): **concluída em 2026-12-09.** `config.rs` lê e valida a configuração em JSON (porta, rede e lista de máquinas; mensagens de erro em português). `access.rs` decide quem pode falar com o agente: só origem do Tailscale (IPv4 `100.64.0.0/10` e IPv6 `fd7a:115c:a1e0::/48`), e confere os cabeçalhos `Host` e `Origin`. **O achado da Tarefa 3 já está tratado e testado:** `is_tailscale` e `source_allowed` aplicam `to_canonical()` por dentro, então o endereço `::ffff:a.b.c.d` que o Android entrega é avaliado como IPv4. 
  - Tarefa 6 (`Agent` e interface HTTP, `agent.rs` e `http.rs`): **concluída em 2026-12-09.** Deixou o núcleo com 86 testes (hoje são 90, com os da Tarefa 7).
    - `agent.rs`: o `Agent` junta a configuração, o estado de cada máquina, a sonda e o envio do pacote. `wake(id)` pede para ligar; `probe_once()` sonda todas as máquinas (ao mesmo tempo); `spawn_probe_loop()` repete a sonda a cada 5 s, ou 2 s enquanto alguma máquina está "ligando"; `status()` devolve o que a página mostra (sem o MAC). O envio fica atrás da abstração `Waker` (`UdpWaker` é o de verdade), para os testes contarem envios sem tocar na rede.
    - Dois pedidos de ligar para a mesma máquina, seguidos ou simultâneos, geram um envio só e uma contagem só (há uma fila por máquina). **O estado só vira "ligando" depois que o pacote saiu**; se o envio falha, nada muda e o erro volta como `não foi possível enviar o pacote: <motivo>`. O `<motivo>` é o texto do sistema operacional, que pode vir em inglês no Android.
    - Uma máquina "ligada" só passa a "desligada" depois de 2 sondas seguidas sem resposta (regra do plano: um ping perdido é comum em Wi-Fi).
    - `http.rs`: `router(agent)`, `bind(porta)` e `serve(agent, portas, parada)`. Rotas: `GET /api/status` e `POST /api/machines/{id}/wake` (responde 202 com a situação da máquina; 404 se o id não existe; 500 se o envio falhou). Um filtro único vale para todo pedido, inclusive caminho que não existe: origem fora do Tailscale ou `Host` estranho dá 403 `{"error":"acesso negado"}`; todo pedido que não seja `GET`/`HEAD` precisa do cabeçalho `X-RemDesk: 1` e de `Origin` igual ao `Host` (ou ausente). Toda resposta sai com `Cache-Control: no-store`. A rota `GET /` (a página) veio na Tarefa 7; qualquer outro caminho sem rota responde 404 `{"error":"não encontrado"}`. Testado: `serve` termina ao receber o aviso de parada mesmo com uma conexão ociosa do navegador ainda aberta, e a porta fica livre em seguida (a Tarefa 8 depende disso para reiniciar o núcleo).
    - **Escuta (mudou em relação ao app de teste da Tarefa 3):** `bind` abre dois soquetes, `0.0.0.0:<porta>` (IPv4, obrigatório) e `[::]:<porta>` marcado "só IPv6" (opcional; `Listeners::serves_ipv6()` diz se abriu). Motivo, medido neste desktop: no Windows, um soquete `[::]` que atende IPv4 e IPv6 abre mesmo com a porta IPv4 já tomada por outro programa, o que esconderia o erro "porta ocupada". Com o IPv6 marcado "só IPv6", os dois soquetes convivem também no Android. **Ainda não conferido no S22**; conferir no passo 7 da Tarefa 8 (abrir a página pelo IPv4 e pelo IPv6 do Tailscale).
    - Dependências novas no núcleo: `axum` 0.8.9 (a mesma da ponte), `socket2` 0.6.5 (já vinha junto com o `tokio`) e, só para os testes, `tower` 0.5.3. Conferido: `cargo ndk -t arm64-v8a build -p remdesk-agent` compila para o Android.
  - Tarefa 7 (a página e o programa de PC): **concluída em 2026-12-09.** `cargo test --workspace` passa com 90 testes no núcleo e 5 no programa de PC.
    - **A página** é um arquivo só, `crates/remdesk-agent/assets/index.html` (HTML, CSS e JavaScript juntos, sem bibliotecas e sem nada baixado da internet), embutido no núcleo com `include_str!` e servido em `GET /` pelo mesmo filtro de acesso das outras rotas (de fora do Tailscale dá 403). Mostra um cartão por máquina (nome, IP, luz e texto de estado, botão "Ligar"), consulta `/api/status` 2 s depois de cada resposta e manda o `POST` de ligar com `X-RemDesk: 1`. Os textos são os da tabela da Tarefa 7 do plano, e um teste confere que todos estão na página.
    - **Como a página se comporta** (decisões do agente; ver o Registro de decisões): no celular o cartão fica encostado na parte de baixo da tela, ao alcance do polegar, e em tela larga fica no alto; segue o tema claro ou escuro do aparelho; "ligando… n s" avança sozinho a cada segundo entre as consultas, com uma barra fina que mostra quanto dos 3 minutos já passou; o botão fica desativado só durante "ligando" e durante o envio. Sem resposta do agente em 8 s, aparece "Sem contato com o agente.", o estado antigo fica esmaecido e o contador para; quando o agente volta, a página se recupera sozinha. Erro devolvido pelo agente ao ligar aparece dentro do cartão daquela máquina, com o texto do campo `error`. Com a aba escondida a página não consulta; ao voltar, consulta na hora. Nomes de máquina entram como texto, nunca como HTML (conferido com um nome cheio de marcas HTML).
    - **Proteção acrescentada:** a página sai com `Content-Security-Policy: frame-ancestors 'none'` e `X-Frame-Options: DENY`, para outro site não conseguir mostrá-la dentro de uma moldura e induzir um toque em "Ligar" (seção 10 do design). Função `page` em `http.rs`.
    - **O programa de PC** é o crate `crates/remdesk-agent-cli`, que gera o binário `remdesk-agent`. Uso: `cargo run -p remdesk-agent-cli -- --config <arquivo.json>`. Ele lê a configuração (aceita arquivo salvo pelo Bloco de Notas ou pelo PowerShell, que põem uma marca invisível no começo), monta o `Agent` com `PingProbe` e `UdpWaker`, abre as portas, inicia a sondagem, serve até o Ctrl+C e avisa se o IPv6 não abriu. Qualquer erro (argumentos, arquivo, configuração, porta ocupada) sai em português com código de saída 1. `"port": 0` na configuração deixa o sistema escolher uma porta livre (os testes usam isso). Não usa biblioteca de argumentos; a única dependência nova é o `tokio` 1.54.1 com `signal`.
    - **Conferido à mão em 2026-12-09**, no navegador embutido do Claude, com o programa de PC neste desktop e MAC fictício: "ligado" com a máquina `127.0.0.1`; com `192.0.2.1`, "desligado", depois "Ligar" levou a "ligando… n s" contando e, aos 3 minutos, a "não ligou" com a dica e a linha "Último comando: hoje, 11:52 — sem resposta em 3 minutos"; derrubar o programa mostrou "Sem contato com o agente." e religar recuperou a página; erro de envio (com um `bind_ip` que não existe) apareceu no cartão; largura de celular e tela larga, tema claro e escuro. Os estados que não dá para provocar depressa ("verificando…", "o desktop respondeu em n s", lista vazia, "ontem" e data antiga, erro 403) foram conferidos trocando a resposta do agente dentro do navegador.
    - **Não conferido:** encerrar com Ctrl+C (as ferramentas do agente não conseguem mandar Ctrl+C a um programa; nos testes o programa é encerrado à força). O dono pode conferir rodando o comando acima em um terminal e apertando Ctrl+C: deve aparecer "Agente encerrado.". A página também não foi vista ainda em um celular de verdade; isso acontece na Tarefa 8, quando ela passar a ser servida pelo S22.
    - **A lógica da página (JavaScript) não tem teste automático**; os testes em Rust só conferem que a página é servida, com os textos e os cabeçalhos certos. Quem mexer nela precisa repetir a conferência à mão.
  - Tarefas 8 a 10: pendentes. A próxima é a Tarefa 8 (ponte JNI definitiva e serviço Android).
  - **Pendências anotadas, fora do escopo:** o `cargo clippy` acusa `chunks_exact_to_as_chunks` em `wol.rs:32` (código da Tarefa 1); é só estilo. O `cargo fmt --check` acusa diferenças antigas em `config.rs`, `machine.rs`, `probe.rs` e na ponte JNI; os arquivos das Tarefas 6 e 7 estão formatados.
- **Como conferir:** `cargo test --workspace` na raiz. Os testes do programa de PC rodam o binário de verdade; se o Windows perguntar sobre o firewall para `remdesk-agent.exe`, a resposta é do dono (os testes usam só `127.0.0.1` e passam com qualquer resposta).
- **Para ver a página no PC sem o S22:** criar um JSON com `"allow_loopback": true`, `"broadcast": "127.255.255.255"` e uma máquina de IP `127.0.0.1` (MAC `AA:BB:CC:DD:EE:FF`), rodar `cargo run -p remdesk-agent-cli -- --config <arquivo>` e abrir `http://127.0.0.1:8765/`. Não usar o MAC verdadeiro do desktop.
- **Instalado neste desktop em 2026-12-09, com autorização do dono:** alvo `aarch64-linux-android` do Rust, `cargo-ndk` 4.1.2 e o NDK do Android `30.0.16248370` (em `%LOCALAPPDATA%\Android\Sdk\ndk\30.0.16248370`). Para compilar para o Android é preciso definir `ANDROID_NDK_HOME` apontando para essa pasta, só na sessão do terminal. **Conferido:** `cargo ndk -t arm64-v8a build -p remdesk-agent` compila o núcleo para o Android. A biblioteca `.so` e o APK também são gerados sem erro.
- **Licença do código: não definida.** O dono ainda não escolheu; não declarar licença nos `Cargo.toml` sem perguntar.
- **Como executar o plano em qualquer agente:** seguir as tarefas na ordem, um passo por vez, escrevendo o teste antes do código e marcando as caixas no arquivo. As menções a "superpowers" no cabeçalho e no último passo do plano são habilidades do Claude Code; em outro agente, ignorá-las e, no fim, perguntar ao dono como juntar o ramo ao `main`.
- **Execução:** nativa (o próprio agente implementa, tarefa por tarefa), por regra do dono. As Tarefas 8 a 10 precisam do S22 alcançável pelo `adb` (cabo ou depuração por Wi-Fi).
- **Depuração por Wi-Fi com o S22 funcionando (2026-12-09).** Este desktop está pareado com o S22 e conectou com `adb connect 192.168.31.245:34101`. A porta muda cada vez que a depuração sem fio é religada (ela se desliga quando o aparelho reinicia ou troca de Wi-Fi): para achar a porta atual, rodar `adb mdns services` e procurar a linha `_adb-tls-connect` do aparelho `adb-RXCW105W9NF`. O pareamento não precisa ser refeito. O S25 Ultra (`192.168.31.67`) também anuncia depuração sem fio, mas não é alvo: não conectar nele.
- **Medido no S22 em 2026-12-09:** modelo SM-S901E, Android 15 (API 35), One UI 7.0, `arm64-v8a`. Bloqueio de tela desativado, tempo limite de tela em 30 s, "permanecer ativo" desligado, Tailscale fora da economia de bateria e com VPN sempre ativada.
- **Risco R7 validado:** `ping` do S22 para `192.168.31.200` respondeu (3 de 3) pelo shell de depuração; de dentro do app também (R8, acima).
- **Como compilar e instalar o app no S22:** `android\gradlew.bat -p android assembleDebug` (roda o `cargo ndk` sozinho e gera `android/app/build/outputs/apk/debug/app-debug.apk`) e depois `adb -s <ip:porta> install -r <apk>`. Usar `-s` porque o S22 aparece duas vezes na lista do `adb`. Para abrir o app já com os campos preenchidos e o servidor ligado: `adb shell am start -S -n com.remdesk.agent/.MainActivity --es ip <IP> --es mac <MAC> --ez serve true`.
- **Versões fixadas no projeto Android:** Gradle 8.14.3 (wrapper), Android Gradle Plugin 8.13.2, Kotlin 2.2.21, `jni` 0.22.4, `axum` 0.8.9, `socket2` 0.6.5. A tela de teste não usa bibliotecas AndroidX.
- **Achados técnicos da Tarefa 3, para as Tarefas 5, 6 e 8:**
  - A biblioteca `jni` 0.22 mudou a API: as funções nativas recebem `EnvUnowned` e usam `with_env(...).resolve::<ThrowRuntimeExAndDefault>()`; `jboolean` é `bool`. O plano foi escrito pensando na API antiga; seguir o modelo de `crates/remdesk-agent-jni/src/lib.rs`.
  - No Android, escutar em `[::]:8765` atende IPv4 e IPv6 de uma vez, e abrir `0.0.0.0:8765` junto falharia. O app de teste (ponte `spike*`) tenta `[::]` e só cai para `0.0.0.0` se der erro; **o servidor definitivo da Tarefa 6 não faz mais assim** (ver a Tarefa 6 acima: IPv4 obrigatório e IPv6 separado, marcado "só IPv6"). Conexões IPv4 que chegam a um soquete `[::]` comum aparecem como `::ffff:a.b.c.d`; o filtro de origem já trata isso com `IpAddr::to_canonical()`.
  - Para achar o IP do Wi-Fi no Kotlin, percorrer todas as redes e pegar a que tem transporte Wi-Fi; a "rede ativa" é a VPN do Tailscale.
- **`adb` fica em** `%LOCALAPPDATA%\Android\Sdk\platform-tools\adb.exe` (não está no PATH).
- **Design da fase 1 aprovado pelo dono em 2026-12-08:** `docs/superpowers/specs/2026-12-08-remdesk-fase1-ligar-remotamente-design.md`.
- **Revisão independente concluída** sem perguntas pendentes. Cinco ajustes de uma segunda revisão já foram aplicados ao documento: filtro de origem para IPv4 e IPv6 do Tailscale; sonda por ping tratada como risco não testado (R7 e R8); bloqueio de tela do S22 como decisão do dono; testes que desligam o desktop marcados como feitos pelo dono; fase 1 declarada sem alerta.
- **As decisões da seção 13 do design foram aprovadas junto com o documento.** O dono confirmou explicitamente que o desktop a ligar é o mesmo de desenvolvimento; por isso os testes que desligam a máquina são feitos por ele.
- **Contexto de segurança física informado pelo dono:** mora sozinho, só a família visita de vez em quando, e não vê problema em o desktop e o S22 ficarem fisicamente acessíveis.
- **Questão em aberto para a fase 2: login automático do Windows.** O dono perguntou se será necessário. A fase 1 não precisa. Na fase 2 a alternativa é o programa do desktop rodar como serviço e mostrar a tela de login. Detalhes na seção 16 do design da fase 1; decidir no design da fase 2. O contexto de segurança física abaixo pesa a favor do login automático.

## Próximos passos

1. Tarefa 8 do plano (ponte JNI definitiva e serviço Android), no ramo `fase1-ligar`, com teste antes do código, em uma sessão nova. Precisa do S22 alcançável pelo `adb`. Depois as Tarefas 9 e 10, uma por vez. O app de teste e a ponte `spike*` são provisórios e saem nas Tarefas 8 e 9.
2. **Atenção na Tarefa 8 (pedir para ligar sem Wi-Fi):** a Tarefa 6 garante que um envio que falha devolve erro e não vira "ligando" (testado inclusive com envio de verdade por um IP local que não existe mais). Mas, pelo plano, sem Wi-Fi o serviço Android configura o núcleo sem `bind_ip` e com difusão `255.255.255.255`; nesse caso o `UdpWaker` deixa o sistema escolher a saída e o envio pode "dar certo" por outra rede (dados móveis ou a VPN), mostrando "ligando" sem o pacote ter chegado em casa. A Tarefa 8 precisa fazer o pedido falhar com mensagem clara quando não há Wi-Fi (por exemplo, um `Waker` que recusa o envio nessa situação) e testar isso no aparelho.
3. **Conferir no S22, na Tarefa 8:** que o agente abre e atende pelo IPv4 e pelo IPv6 do Tailscale com os dois soquetes da Tarefa 6.
4. **Conferir no S25 Ultra, quando a página estiver no S22 (Tarefa 8 ou 9):** que o botão "Ligar" fica confortável com uma mão e que as letras estão de bom tamanho. Até aqui a página só foi vista em um navegador de computador com largura de celular.

### Pendências do dono

- **BIOS:** ajustada pelo dono em 2026-12-08 e confirmada em 2026-12-09: o desktop liga pela rede.
- **Tailscale do S25 Ultra caiu sozinho em 2026-12-09** (o ícone da VPN sumiu, provavelmente ao sair do Wi-Fi; a causa não foi investigada). Sem ele o S25 não alcança `http://galaxy-s22:8765/`. **O dono informou em 2026-12-09 que já ajustou o S25** conforme a sugestão ("VPN sempre ativada" para o Tailscale, sem "Bloquear conexões sem VPN", e app em bateria "Não restrito", como no S22). Não foi conferido pelo agente (o S25 não é alvo do `adb`). Se voltar a cair mesmo assim, investigar.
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
| 2026-12-09 | O agente escuta em dois soquetes (IPv4 obrigatório e IPv6 "só IPv6" opcional), como o plano descreve, e não em um `[::]` único com queda para `0.0.0.0`, como o app de teste | Agente; **o dono ainda não conferiu** | Medido no Windows: o `[::]` único abre mesmo com a porta IPv4 ocupada e esconderia esse erro. Se no S22 o IPv6 não abrir, o agente segue só por IPv4 (o Tailscale também tem IPv4). Para mudar: `bind` e `listen` em `http.rs` |
| 2026-12-09 | O estado só vira "ligando" depois que o pacote saiu (o plano dizia marcar antes e desfazer se o envio falhasse) | Agente; **o dono ainda não conferiu** | Assim um envio que falha nunca aparece como "ligando", nem por um instante. Efeito visível: durante o envio (cerca de 0,2 s) a página ainda mostra o estado anterior. Para mudar: `Agent::wake` em `agent.rs` |
| 2026-12-09 | O motivo de uma falha de envio é mostrado com o texto do sistema operacional, sem tradução | Agente; **o dono ainda não conferiu** | O plano só fixa o começo da frase ("não foi possível enviar o pacote: "). No Android o motivo pode aparecer em inglês. Para mudar: `AgentError::SendFailed` em `agent.rs` |
| 2026-12-09 | Visual da página: "painel do gabinete" (luz de estado como a do PC, botão "Ligar" grande com o símbolo de energia), tema claro ou escuro conforme o aparelho, letras do próprio sistema | Agente (o design deixa o visual a critério de quem constrói); **o dono ainda não conferiu** | Nada é baixado da internet: a página vem inteira do S22. Para mudar: o bloco `<style>` de `assets/index.html` |
| 2026-12-09 | No celular o cartão fica encostado na parte de baixo da tela; em tela larga fica no alto | Agente; **o dono ainda não conferiu** | O design pede "uma mão, botão grande": embaixo o polegar alcança. Para mudar: a regra `.conteudo` em `assets/index.html` |
| 2026-12-09 | Enquanto a máquina está "ligando", a página não mostra a linha "Último comando"; ela aparece quando o pedido termina (respondeu ou esgotou) | Agente; **o dono ainda não conferiu** | A tabela do plano só tem texto para "respondeu" e "sem resposta"; o estado "ligando… n s" já diz o que está acontecendo. Para mudar: função `pintar` em `assets/index.html` |
| 2026-12-09 | Data do último comando aparece como "hoje, 14:32", "ontem, 14:32" ou "08/12/2026, 14:32"; tempo no ar como "menos de 1 minuto", "12 minutos", "3 horas", "6 dias" | Agente, seguindo o esboço do design; **o dono ainda não conferiu** | O plano diz só "data e hora local" e "tempo". Para mudar: funções `dataHora` e `tempo` em `assets/index.html` |
| 2026-12-09 | Sem resposta do agente em 8 s a página mostra "Sem contato com o agente.", esmaece o estado antigo e para o contador; o botão continua ativo. Erro que o agente devolve ao ligar aparece dentro do cartão da máquina | Agente; **o dono ainda não conferiu** | O plano dá os textos, não onde nem quando aparecem. Um erro sem o campo `error` também vira "Sem contato com o agente." Para mudar: funções `pedir`, `contato` e `ligar` em `assets/index.html` |
| 2026-12-09 | A página não pode ser mostrada dentro de uma moldura por outro site (dois cabeçalhos a mais na resposta de `GET /`) | Agente; **o dono ainda não conferiu** | Fecha um caminho que o design pede para fechar: um site malicioso induzir um toque em "Ligar". Efeito: a página só abre direto no navegador. Para mudar: função `page` em `http.rs` e o teste `pagina_nao_pode_ser_emoldurada` |
| 2026-12-09 | No programa de PC, todo erro sai com código 1 (inclusive argumentos errados) e não há biblioteca de argumentos; `"port": 0` deixa o sistema escolher a porta | Agente; **o dono ainda não conferiu** | O plano só pede código 1 para erro de configuração; um código só é mais simples. Para mudar: `main.rs` do `remdesk-agent-cli` |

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
- **Tailscale (conferido na web em 2026-12-09):** o plano pessoal gratuito cobre até 6 usuários na mesma rede, com aparelhos de usuário ilimitados, só para uso não comercial (mudou em abril de 2026; antes eram 3). Dá para compartilhar um aparelho com alguém de outra conta gratuita ("compartilhar dispositivo"), sem gastar vaga de usuário. Conferir a página de preços antes de decidir, porque isso muda.
- **Headscale (perguntado pelo dono em 2026-12-09; nada decidido):** é um servidor de coordenação de código aberto que substitui o do Tailscale; os aplicativos do Tailscale continuam sendo usados, apontados para ele. Precisa de uma máquina sempre ligada, alcançável da internet por HTTPS com um domínio. Não funciona atrás do proxy nem do túnel da Cloudflare (está na documentação do Headscale). Em casa (Raspberry Pi) só serve se a internet tiver IP público e porta aberta no roteador. O dono pensa em uma rede para cerca de 10 pessoas da família. As faixas de endereço padrão do Headscale são as mesmas do Tailscale (`100.64.0.0/10` e `fd7a:115c:a1e0::/48`), então o filtro de origem do RemDesk continuaria valendo; conferir se um dia for adotado.

## Onde ficam as coisas

| Caminho | Conteúdo |
|---|---|
| `AGENTS.md` | Este arquivo |
| `CLAUDE.md` | Só aponta para este arquivo, para o Claude Code lê-lo |
| `docs/superpowers/specs/` | Documentos de design, um por fase |
| `docs/superpowers/plans/` | Planos de implementação, um por fase |
| `crates/remdesk-agent/` | Núcleo em Rust (pacote de ligar, sonda por ping, estado da máquina, configuração, regras de acesso, o `Agent` que junta tudo e a interface HTTP) |
| `crates/remdesk-agent/assets/index.html` | A página de controle (HTML, CSS e JavaScript em um arquivo só), embutida no núcleo |
| `crates/remdesk-agent-cli/` | Programa de PC `remdesk-agent`, que roda o núcleo a partir de um arquivo JSON; os testes em `tests/cli.rs` rodam o binário de verdade |
| `crates/remdesk-agent-jni/` | Ponte entre o núcleo e o app Android (provisória até a Tarefa 8) |
| `android/` | Projeto do app Android (tela de teste provisória até a Tarefa 9) |
