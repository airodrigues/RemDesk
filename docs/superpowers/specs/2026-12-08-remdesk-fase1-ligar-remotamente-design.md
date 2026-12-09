# RemDesk — Fase 1: ligar o desktop de fora de casa

Data: 2026-12-08
Estado: aprovado pelo dono em 2026-12-08

## 1. Intenção

O RemDesk é um software de acesso remoto escrito em Rust, do zero, usando o RustDesk apenas como referência de funcionalidade (nenhum código copiado).

O cenário que move o projeto: um Android antigo (Galaxy S22) fica em casa, ligado na tomada. De fora de casa, o dono aciona esse aparelho para **ligar o desktop** e depois **usa o desktop remotamente**.

Este documento cobre só a **fase 1: ligar o desktop**. As fases seguintes terão documentos próprios:

- Fase 2: ver a tela e controlar mouse e teclado.
- Depois: som, arquivos e área de transferência.

O RustDesk não resolve a fase 1: o Wake-on-LAN dele é enviado pelo próprio aparelho que controla, então só funciona dentro da mesma rede local.

## 2. Objetivos

1. De fora de casa, pelo S25 Ultra ou por um computador, abrir uma página no navegador, apertar "Ligar" e o desktop ligar.
2. A página mostra se o desktop está desligado, ligando ou ligado, sem precisar adivinhar.
3. O S22 funciona sozinho: volta a operar depois de reiniciar ou de uma queda de energia, sem ninguém tocar nele.
4. O núcleo em Rust também roda em um PC comum, para ser testado sem o Android.

## 3. Fora do escopo da fase 1

- Compartilhar tela, mouse e teclado (fase 2).
- Desligar ou suspender o desktop remotamente (precisa de um programa no desktop; vem com a fase 2).
- Acesso sem Tailscale, a partir de um navegador qualquer.
- Vários usuários, contas ou permissões.
- Publicar o app em loja. A instalação é por cabo, com depuração USB.
- iOS.

## 4. O que tornaria isso um fracasso, mesmo funcionando

- Abrir qualquer porta da casa para a internet.
- Exigir que alguém mexa no S22 no dia a dia.
- Copiar código do RustDesk (licença AGPL-3.0).
- A página mentir sobre o estado. Enquanto ela abrir, o que mostra tem de ser verdade.

Limite conhecido e aceito: a fase 1 **não tem alerta**. Se o agente do S22 cair, o dono só descobre quando tentar abrir a página e ela não abrir. Por isso a robustez do agente (objetivo 3) pesa tanto.

## 5. Ambiente e restrições conhecidas

**Desktop a ser ligado** (medido em 2026-12-08):

- Windows 11 Pro, placa-mãe ASUS TUF GAMING B550M-PLUS WIFI II, BIOS 3636.
- Rede com fio: Realtek Gaming 2.5GbE, MAC `58-11-22-4B-38-6C`, IP `192.168.31.200` recebido por DHCP, máscara /24.
- No Windows: "Wake on Magic Packet" e "Shutdown Wake-On-Lan" ligados; Inicialização Rápida desligada; a placa está autorizada a acordar a máquina.
- O firewall tem a regra de resposta a ping ativa (eco ICMPv4 no perfil Público, que é o perfil atual da rede). Isso foi lido na configuração; **ainda não foi testado** com um ping de verdade vindo do S22 (risco R7).
- **Este desktop é também a máquina de desenvolvimento**, onde o agente de IA trabalha. Qualquer teste que o desligue interrompe a sessão de trabalho (ver seção 12).
- Na BIOS, ainda a conferir pelo dono: **Advanced → APM Configuration → Power On By PCI-E = Enabled** e **ErP Ready = Disabled**.

**Aparelho que fica em casa:** Galaxy S22, com depuração USB, no Wi-Fi da mesma rede do desktop. Estava com Android 14 em 2026-12-08 e sendo atualizado; a versão final deve ser conferida no aparelho antes de fixar as regras de serviço em segundo plano, que mudam entre versões do Android. Tailscale já instalado.

**Aparelhos que controlam:** Galaxy S25 Ultra (Android 17, Tailscale já instalado) e computadores do dono, pelo navegador. O Tailscale ainda não está instalado no desktop nem nos outros computadores.

**Ferramentas já instaladas no desktop de desenvolvimento:** Rust 1.100 (só o alvo Windows), Flutter, Java 21, git, gh, SDK do Android (plataformas 33 e 36, platform-tools). Faltam: NDK do Android, alvo `aarch64-linux-android` no Rust, `cargo-ndk`.

## 6. Abordagens consideradas

A questão central é como um comando vindo de fora chega ao S22, que está atrás do roteador de casa.

| Abordagem | Como funciona | Preço a pagar |
|---|---|---|
| **Cloudflare** (Worker + Durable Object) | O S22 mantém uma conexão de saída com um serviço na Cloudflare, que também serve a página | Gratuito, sem servidor para manter, mas preso à Cloudflare; na fase 2 o vídeo precisaria de um serviço de repasse à parte |
| **Servidor próprio em Rust** (VPS) | Igual, mas o ponto de encontro é um servidor nosso, como o `rustdesk-server` | Cerca de R$ 25 a 30 por mês, um servidor público para manter, e é preciso escrever login, HTTPS e repasse de vídeo |
| **Tailscale** | Todos os aparelhos do dono entram em uma rede privada; o controle fala direto com o S22 | Depende de uma empresa terceira e só funciona em aparelhos com o Tailscale instalado; em troca, não há servidor, domínio nem login para escrever |

Descartadas logo de início: abrir porta no roteador (muitas operadoras não dão IP público, e expõe a casa) e mensageiro de terceiros como o Telegram (resolve só o ligar, não serve para a fase 2).

**Escolha do dono: Tailscale.** Ele chegou a escolher o servidor próprio e depois perguntou pelo Tailscale. A escolha se justifica porque o uso é pessoal (um dono, aparelhos dele), o resultado sai com muito menos código e nada fica exposto na internet.

**Consequência assumida:** a parte de "encontrar e conectar os aparelhos" do RustDesk não é escrita agora. As mensagens entre as partes devem ser desenhadas sem depender do Tailscale (ver seção 9), para que um servidor próprio possa ser acrescentado depois.

## 7. Como funciona

```
 fora de casa                          dentro de casa
┌──────────────┐   rede privada    ┌────────────────────┐   Wi-Fi → cabo   ┌──────────┐
│ S25 Ultra ou │   do Tailscale    │ S22: agente RemDesk│  pacote mágico   │ Desktop  │
│ computador   │ ────────────────► │ (página + comando) │ ───────────────► │ (placa   │
│ (navegador)  │ ◄──────────────── │                    │ ◄─────────────── │ de rede) │
└──────────────┘   estado          └────────────────────┘   resposta a ping└──────────┘
```

1. O dono abre no navegador o endereço do S22 na rede do Tailscale.
2. O agente no S22 serve a página, que mostra o estado do desktop.
3. Ao apertar "Ligar", a página manda o comando ao agente.
4. O agente envia o pacote mágico pelo Wi-Fi de casa para o MAC do desktop.
5. O agente passa a sondar o desktop pela rede local e informa à página quando ele responder, ou que o tempo esgotou.

### A página

```
┌──────────────────────────────────┐
│ RemDesk                          │
│                                  │
│ Desktop            ○ desligado   │
│ 192.168.31.200                   │
│                                  │
│          [   Ligar   ]           │
│                                  │
│ Último comando: hoje, 14:32      │
│ O desktop respondeu em 38 s      │
│                                  │
│ Agente no ar há 6 dias · v0.1.0  │
└──────────────────────────────────┘
```

Estados do desktop que a página mostra:

- **desligado**: não responde à sonda.
- **ligando**: comando enviado, aguardando resposta. Mostra o tempo decorrido.
- **ligado**: respondeu à sonda.
- **não ligou**: o tempo de espera esgotou. A página sugere o que conferir (cabo, BIOS, energia).

A página precisa funcionar bem no celular (uma mão, botão grande) e no computador. O visual além disso fica a critério de quem constrói.

## 8. As peças

### 8.1 Núcleo do agente (Rust)

Faz todo o trabalho de rede. É uma biblioteca, usada de dois jeitos: dentro do app Android e como um programa de linha de comando no PC (para testes e para quem quiser rodar o agente em outro aparelho sempre ligado).

Responsabilidades:

- **Montar e enviar o pacote mágico** para um MAC. Enviar mais de uma vez, para o endereço de difusão da rede local, saindo pela interface Wi-Fi.
- **Servir a página e a interface de comandos** por HTTP.
- **Sondar o desktop** para saber se está ligado. A sonda planejada é por ping, sujeita aos riscos R7 e R8. A forma de sondar fica atrás de uma abstração, porque na fase 2 o próprio programa do desktop vai avisar que está no ar.
- **Manter o estado** de cada máquina (desligado, ligando, ligado, não ligou) e o registro do último comando.
- **Recusar quem não vem da rede privada** (ver seção 10).

### 8.2 Casca Android (Kotlin, o mínimo possível)

O Android exige código próprio dele para manter um serviço vivo. A casca faz só isso:

- Um **serviço em primeiro plano**, com notificação permanente, que carrega o núcleo em Rust.
- **Início automático** quando o aparelho liga.
- Pedido para ficar **fora da economia de bateria**.
- Manter o **Wi-Fi acordado**.
- **Uma tela só**, com: estado do serviço, o endereço para abrir no navegador, a lista de máquinas (nome, MAC, IP) com edição, e um botão "Testar ligar".

Requisito de plataforma: Android 10 ou mais novo. O S22 atende.

### 8.3 Configuração

Fica guardada no S22 e é editada só na tela do app, não pela página. Contém uma lista de máquinas; cada uma tem nome, MAC e IP para a sonda. Começa com uma máquina, o desktop. Suportar a lista custa quase nada e evita refazer depois.

## 9. Interface de comandos

HTTP com JSON, pensada para não depender do Tailscale.

| Chamada | O que faz |
|---|---|
| `GET /` | Devolve a página |
| `GET /api/status` | Estado do agente (versão, tempo no ar) e de cada máquina (estado, hora e resultado do último comando) |
| `POST /api/machines/{id}/wake` | Envia o pacote mágico e põe a máquina em "ligando" |

Regras de comportamento:

- Pedir para ligar uma máquina que já está "ligando" não reenvia nem reinicia a contagem; devolve o estado atual.
- Pedir para ligar uma máquina "ligada" é aceito e não faz mal: envia o pacote e o estado continua "ligado".
- O tempo de espera por resposta é de 3 minutos antes de "não ligou".
- A página consulta o estado periodicamente. Se usar outra técnica de atualização, fica a critério de quem constrói.

## 10. Segurança

- **Quem entra:** só quem está na rede privada do dono no Tailscale. O agente aceita apenas conexões que chegaram por essa rede e recusa todo o resto, inclusive a rede Wi-Fi de casa. O Tailscale dá a cada aparelho um endereço IPv4 (faixa `100.64.0.0/10`) e um IPv6 (faixa `fd7a:115c:a1e0::/48`), e o navegador pode usar qualquer um dos dois; a regra vale para ambos. O mecanismo fica a critério de quem constrói.
- **Sem login próprio na fase 1.** A rede privada é a autenticação. É uma decisão minha (ver seção 13): ligar um computador é uma ação de baixo risco, e a rede é só do dono. A fase 2, que dá controle da máquina, terá proteção adicional própria.
- **Proteção contra páginas maliciosas:** um site aberto no navegador do dono não pode conseguir disparar o comando. As chamadas que mudam estado exigem um cabeçalho próprio e conferem a origem do pedido.
- **Sem HTTPS na fase 1.** O tráfego já viaja cifrado dentro do túnel do Tailscale. O navegador vai marcar a página como "não segura"; isso é aceito nesta fase.
- **Nada exposto na internet.** Nenhuma porta aberta no roteador.

## 11. Riscos a tirar do caminho primeiro

Antes de construir o produto, validar nesta ordem, com o teste mais barato possível:

| # | Risco | Como validar |
|---|---|---|
| R1 | A placa não liga a partir de desligado | Dono ajusta a BIOS e testa com um app pronto de Wake-on-LAN no S22 |
| R2 | O roteador não repassa a difusão do Wi-Fi para o cabo | Mesmo teste do R1 |
| R3 | Um app no Android não recebe conexões que chegam pelo Tailscale (que é a VPN de outro app) | Protótipo descartável: um servidor mínimo no S22, acessado do S25 pelo 4G |
| R4 | Com a VPN ativa, a difusão não sai pelo Wi-Fi | Protótipo descartável enviando o pacote com o Tailscale ligado |
| R5 | O Samsung encerra o serviço em segundo plano com o tempo | Deixar rodando alguns dias e conferir |
| R6 | Depois de uma queda de energia, a placa só volta a aceitar o pacote mágico após um boot | Teste manual: tirar da tomada, religar, tentar ligar |
| R7 | O desktop não responde a ping vindo do S22, apesar da regra do firewall | Dono faz um ping do S22 para o desktop, junto com o teste do R1 |
| R8 | Um app Android não consegue fazer ping sem acesso de administrador (root) | Protótipo descartável, junto com o R3 |

Se R1 ou R2 falharem, o projeto para até resolver o hardware ou o roteador. Se R7 ou R8 falharem, a sonda muda de técnica (por exemplo, tentar abrir uma conexão em uma porta do desktop); a abstração da seção 8.1 existe para isso. Se R3 falhar, a alternativa é o agente abrir ele mesmo a conexão de saída para um ponto de encontro, o que reabre a escolha da seção 6.

## 12. Como saber que está pronto

Os testes 1, 2 e 5 e o risco R6 desligam o desktop, que é a máquina de desenvolvimento. O agente de IA não consegue rodá-los nem observá-los: **são feitos pelo dono**, de preferência todos de uma vez, e o resultado é relatado na sessão seguinte.

1. Desktop desligado pelo "Desligar" do Windows. S25 Ultra no 4G/5G, com Tailscale. Abrir a página, apertar "Ligar": o desktop liga e a página mostra "ligado".
2. O mesmo, a partir de um computador fora da rede de casa.
3. Um aparelho fora da rede do Tailscale não consegue abrir a página nem disparar o comando.
4. Reiniciar o S22 e não tocar nele: em poucos minutos a página volta a abrir. Se o dono preferir manter o bloqueio de tela do S22 (decisão 11 da seção 13), este teste passa a ser: reiniciar, desbloquear uma vez, e a página volta a abrir.
5. Com o cabo de rede do desktop desconectado, apertar "Ligar" leva a "não ligou" depois do tempo de espera, e não a um "ligando" eterno.
6. Sete dias seguidos na tomada sem o agente cair.
7. Os testes automáticos do núcleo passam no PC: bytes do pacote mágico, leitura de MAC, transições de estado, recusa de origem fora da rede privada, regras da seção 9.

## 13. Decisões minhas, para o dono conferir

Estas não foram ditas pelo dono; eram propostas minhas. O dono aprovou o documento inteiro em 2026-12-08, o que as inclui; as decisões 11 e 12 ele confirmou explicitamente.

1. **Núcleo em Rust com casca mínima em Kotlin.** Tudo em Kotlin seria menos código para a fase 1, mas o projeto é em Rust e o núcleo será reaproveitado.
2. **A página é HTML e JavaScript simples**, embutida no agente. Não usa Rust no navegador nesta fase.
3. **Sem login próprio** na fase 1 (seção 10).
4. **HTTP sem HTTPS** na fase 1 (seção 10).
5. **O agente recusa conexões da própria rede Wi-Fi de casa**; em casa também se acessa pelo Tailscale.
6. **A configuração é editada só no app do S22**, não pela página.
7. **Lista de máquinas** em vez de uma máquina fixa.
8. **Tempo de espera de 3 minutos** antes de "não ligou".
9. **O núcleo também vira um programa de PC.**
10. **O Flutter, que está instalado, não é usado** na fase 1: o agente quase não tem tela.
11. **Remover o bloqueio de tela do S22.** **Confirmado pelo dono em 2026-12-08: o bloqueio será removido.** Era uma decisão de segurança dele. Com bloqueio (PIN, senha ou digital), depois de reiniciar o Android espera alguém desbloquear antes de iniciar os apps, então o S22 não volta sozinho após uma queda longa de energia. Proponho remover, porque o aparelho fica em casa e só serve a isto. A alternativa é manter o bloqueio e aceitar um desbloqueio manual depois de cada reinício; quem pegar o S22 desbloqueado tem acesso à rede privada do Tailscale.
12. **O desktop a ser ligado é este mesmo**, onde o desenvolvimento acontece. **Confirmado pelo dono em 2026-12-08.**

## 14. O que o dono precisa fazer

- Conferir a BIOS e fazer o teste do R1/R2, aproveitando para fazer o ping do R7.
- Tailscale: já instalado no S22 e no S25 Ultra. Falta instalar nos computadores de onde o dono vai controlar, e conferir que todos os aparelhos estão na mesma conta.
- No S22: ativar a VPN sempre ligada para o Tailscale, ativar a proteção de bateria e decidir sobre o bloqueio de tela (decisão 11 da seção 13).
- Rodar os testes que desligam o desktop (seção 12) e contar o resultado.
- No roteador: fixar o IP `192.168.31.200` para o desktop (reserva de DHCP), para a sonda não perder a máquina.
- Autorizar, quando chegar a hora, a instalação do NDK do Android, do alvo Android do Rust e do `cargo-ndk` neste desktop.

## 15. Fica a critério de quem constrói

- Organização do repositório e nomes dos pacotes Rust.
- Bibliotecas de HTTP, de execução assíncrona e de ligação Rust–Kotlin.
- Como a casca Kotlin passa ao núcleo a interface Wi-Fi por onde o pacote deve sair.
- Tipo do serviço em primeiro plano do Android e detalhes de permissões, conferidos na documentação atual do Android.
- Porta em que o agente escuta.
- Visual da página e da tela do app, dentro do esboço da seção 7.
- Formato exato do JSON.

## 16. Anotado para a fase 2

Nada disto é construído agora; fica registrado para não se perder.

- Depois de ligado por comando, o desktop para na tela de login do Windows, sem sessão de usuário. O programa do desktop precisará rodar como serviço e conseguir mostrar e controlar essa tela.
- O navegador exige página segura (HTTPS) para decodificar vídeo. Será preciso resolver isso no desktop; o Tailscale no Windows oferece certificado.
- O próprio programa do desktop avisará que está no ar, substituindo a sonda por ping.
- O Tailscale precisará estar ativo no desktop antes do login.
- **Login automático do Windows (autologon): questão em aberto para a fase 2.** O dono perguntou se será necessário. A fase 1 não precisa dele. Na fase 2 há dois caminhos: (a) o programa do desktop roda como serviço e mostra a tela de login, e o dono digita a senha remotamente, como faz o RustDesk; (b) login automático, que dispensa essa peça difícil mas deixa o computador aberto, sem senha, para quem o ligar fisicamente. Um meio-termo é começar por (b) para ver a tela funcionando cedo e construir (a) depois. A decisão é do dono, no design da fase 2. Dado relevante que ele informou em 2026-12-08: mora sozinho, só a família visita de vez em quando, e não vê problema em o desktop e o celular ficarem fisicamente acessíveis. Isso pesa a favor do caminho (b).
