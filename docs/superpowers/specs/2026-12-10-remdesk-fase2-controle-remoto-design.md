# RemDesk — Fase 2: ver a tela e controlar o desktop de fora de casa

Data: 2026-12-10
Estado: aprovado pelo dono em 2026-12-10

## 1. Intenção

A fase 1 liga o desktop de fora de casa. A fase 2 é, nas palavras do dono, "o RemDesk mesmo": de outro computador, abrir uma página no navegador, ver a tela do desktop e usar mouse e teclado como se estivesse sentado nele, do jeito que o TeamViewer e o AnyDesk fazem.

**Para que o dono quer isso** (dito por ele em 2026-12-10): o desktop é a máquina mais potente que ele tem. Fora de casa ele usa um notebook de 15 polegadas e, às vezes, o computador da empresa. Algumas tarefas só o desktop dá conta. O uso típico é: ligar o desktop pelo S25 Ultra, conectar pelo notebook, abrir o Claude ou outro programa, pôr um trabalho pesado para rodar e deixar processando. Ele não vai passar horas trabalhando conectado; vai mexer um pouco e voltar depois para ver o andamento. Enquanto mexe, quer texto nítido e mouse sem atraso.

Todo o código é escrito do zero. O RustDesk serve só de referência do que um programa desses faz; nenhum código dele é copiado (licença AGPL-3.0).

## 2. Objetivos

1. Do notebook, com o Tailscale ligado, abrir um endereço no navegador, digitar a senha do RemDesk e ver a tela do desktop, com mouse e teclado funcionando.
2. Funcionar a partir do desktop recém-ligado pela fase 1: a tela de login do Windows aparece na página e o dono digita a senha do Windows de longe.
3. Não ficar preso de longe: a janela de permissão do Windows ("Deseja permitir que este aplicativo faça alterações?", chamada UAC) e a tela bloqueada também aparecem e podem ser usadas.
4. O que o dono iniciar continua rodando quando ele fecha a página ou a internet cai. Ao reconectar, a tela está onde ele deixou.
5. Texto nítido com a tela parada e resposta rápida enquanto ele mexe. O ponteiro do mouse responde na hora.
6. No S25 Ultra, a mesma página serve para olhar o andamento e dar toques simples.
7. Um estranho não chega nem à tela de senha: só aparelhos da conta do dono no Tailscale alcançam a página, e ainda precisam da senha do RemDesk.

## 3. Fora do escopo da fase 2

- Som, transferência de arquivos e área de transferência. Isso inclui copiar um texto no notebook e colar no desktop; o dono confirmou em 2026-12-10 que fica para depois.
- Controlar o desktop sem o Tailscale no aparelho que controla. O dono levantou essa ideia em 2026-12-10 e desistiu dela ao ouvir o que mudaria (ver seção 6.1).
- Conforto de uso pelo celular (gestos elaborados, teclado virtual próprio). No celular fica só o básico da seção 8.5.
- Mostrar dois monitores ao mesmo tempo.
- Apagar os monitores de casa enquanto o dono mexe de longe ("modo privacidade").
- Botão de desligar, reiniciar ou suspender na página. O dono usa o menu Iniciar do Windows pela tela remota.
- Login automático do Windows. O dono decidiu não usar (seção 6.2).
- Vários usuários, contas ou permissões. Há um dono e uma senha.
- Controlar outras máquinas além deste desktop, e desktops que não sejam Windows.
- Instalador com assistente, atualização automática e assinatura digital do programa.
- Navegadores além do Chrome e do Edge. Firefox e Safari podem funcionar, sem garantia (seção 5).
- Jogos e vídeo em tela cheia com fluidez de jogo. Não é o uso do dono.

## 4. O que tornaria isso um fracasso, mesmo funcionando

- A página ser alcançável por quem não está na rede do Tailscale do dono, ou pela rede de casa.
- A imagem acumular atraso: o dono mexe e vê o resultado segundos depois. Se a rede não dá conta, o programa pula quadros e baixa a qualidade; nunca enfileira.
- A página mostrar uma imagem congelada como se fosse ao vivo. Sem contato com o desktop, ela diz isso.
- Depois da etapa 2, o dono ficar preso de longe em uma tela que a página não mostra ou não deixa usar.
- Uma tecla ficar "presa" no desktop (Ctrl, Alt, Shift) depois de a página perder o foco ou a conexão cair.
- O serviço virar uma porta para outra conta do Windows ganhar poderes de administrador (seção 10).
- Enfraquecer o Windows como atalho: desligar a proteção da janela de permissão, tirar a senha da conta, ligar o login automático.
- Copiar código do RustDesk, ou depender de biblioteca com licença GPL ou AGPL (a licença do RemDesk ainda não foi definida pelo dono).
- Mexer no S22 antes do fim dos sete dias do aceite da fase 1 (2026-12-17, 13:35).

## 5. Ambiente e restrições conhecidas

Tudo abaixo foi **lido neste desktop em 2026-12-10**, sem alterar nada. O que não foi testado está marcado.

**O desktop a controlar** (é também a máquina de desenvolvimento, onde o agente de IA trabalha):

- Windows 11 Pro, versão 10.0.26300. Processador AMD Ryzen 7 5800X3D (8 núcleos), 128 GB de memória.
- Placa de vídeo NVIDIA GeForce RTX 4080 SUPER, driver 32.0.16.2147. Ela tem compressor de vídeo próprio (H.264, HEVC e AV1), que não pesa no processador.
- **Dois monitores:** o principal, 2560×1440 a 143 Hz, e um segundo, 1920×1200, à esquerda do principal (o Windows o posiciona em coordenadas negativas: x de −1920 a 0). Há também dois drivers de monitor virtual instalados por programas de realidade virtual ("Meta Virtual Monitor" e "Virtual Desktop Monitor"), sem tela ativa. **Quando o dono está fora, os dois monitores ficam ligados, dormindo** (dito por ele em 2026-12-10); eles não são desligados no botão nem na régua.
- **Contas do Windows:** a do dono (`airod`) é local e exige senha. Não há login automático. Existe uma conta `admin`, ativa e marcada como "não exige senha"; **não foi testado se ela tem senha** (pendência do dono, seção 15). Existem duas contas criadas por ferramentas de IA (`CodexSandboxOffline` e `CodexSandboxOnline`).
- **Tela de login:** o Windows não pede Ctrl+Alt+Del para entrar (`DisableCAD` = 1).
- **Janela de permissão (UAC):** ligada, e aparece na "área de trabalho segura" do Windows (`PromptOnSecureDesktop` = 1), um ambiente separado que programas comuns não enxergam.
- **Energia:** suspensão (S3) disponível; hibernação desligada. O tempo de ociosidade até suspender **não foi lido** (o comando não devolveu o valor). A proteção de tela está ativa e não bloqueia a sessão.
- **Teclado:** layout Estados Unidos (Internacional), com teclas mortas para acentos, no idioma português do Brasil.
- **Rede:** o perfil da rede com fio no firewall é Público; o da interface do Tailscale é Privado.

**Tailscale neste desktop:**

- Versão 1.106.4, serviço em início automático. Nome `desktop-air`, endereço `100.111.150.85`, nome completo `desktop-air.tail7bce2d.ts.net`.
- **O modo "executar sem supervisão" está desligado** (a chave `ForceDaemon` não existe nas preferências). Pela documentação do Tailscale, nesse estado ele só conecta depois que alguém entra na conta do Windows. **Lido na configuração; não testado**, porque o teste exige reiniciar o desktop. Consequência: hoje, o desktop ligado de longe fica parado na tela de login e inalcançável.
- **Os certificados HTTPS do Tailscale estão desligados** na rede do dono (`CertDomains` vazio). Não há nenhuma configuração de `tailscale serve`.
- A chave deste desktop no Tailscale expira em 2027-06-07.
- O caminho até o S22 é direto pela rede de casa.

**Aparelhos que controlam:**

- **Notebook do dono**, tela de 15 polegadas (ele não lembrava a resolução). É o controle principal. O Tailscale ainda não está instalado nele; o dono instala e entra com a mesma conta.
- **Computador da empresa**, uso menos frequente. Só funciona se o dono conseguir instalar o Tailscale nele; muitas empresas bloqueiam.
- **Galaxy S25 Ultra** (Tailscale já instalado): liga o desktop pela página do S22 e serve para olhar o andamento.

**O que o navegador exige** (conferido na documentação em 2026-12-10):

- O decodificador de vídeo embutido do navegador (WebCodecs) só funciona em página segura (HTTPS). Uma página aberta em `127.0.0.1` também conta como segura (está na documentação dos navegadores), o que permite testar no próprio desktop.
- Capturar teclas especiais (Alt+Tab, Esc) só é possível com a API "Keyboard Lock": existe no Chrome e no Edge, não existe no Firefox nem no Safari, exige HTTPS e só vale com a página em tela cheia. A documentação não diz se a tecla Windows entra (risco R9).

**Restrições de trabalho:**

- Travar a sessão, sair da conta ou reiniciar este desktop interrompe o agente de IA. Esses testes são do dono (seção 13).
- Instalar um serviço do Windows, mudar a configuração do Tailscale ou mudar uma política do Windows exige autorização do dono, pedida na hora.
- O S22 não pode ser tocado antes de 2026-12-17, 13:35.

## 6. Abordagens consideradas

### 6.1 A conexão entre o aparelho que controla e o desktop

O Tailscale já era decisão do dono desde a fase 1. Em 2026-12-10 ele levantou a ideia de usar o Tailscale só para ligar e controlar o desktop sem VPN.

| Abordagem | Como funciona | Preço a pagar |
|---|---|---|
| **Tailscale** | O notebook e o desktop estão na mesma rede privada e falam direto | O Tailscale precisa estar instalado em todo aparelho que controla |
| **Sem VPN** | A porta do desktop fica alcançável pela internet, por meio de um ponto de encontro (Cloudflare ou servidor próprio) | Qualquer pessoa no mundo chega à tela de senha e pode tentar; a senha vira a primeira barreira; reabre a escolha da fase 1; mais trabalho |

**Escolha do dono: Tailscale.** Ele instala o Tailscale no notebook e em qualquer outro computador de onde quiser controlar, com a mesma conta.

### 6.2 A tela de login do Windows

Ligado de longe, o desktop para na tela de login.

| Abordagem | Como fica | Preço a pagar |
|---|---|---|
| **A. Login automático** | O Windows entra sozinho na conta e o RemDesk inicia junto, como programa comum | Quem ligar o desktop fisicamente entra sem senha. De longe, o dono trava na janela de permissão (UAC) e na tela bloqueada, que um programa comum não enxerga |
| **B. Serviço do Windows** | O RemDesk inicia com o Windows, antes do login, com os poderes do sistema. O dono digita a senha do Windows de longe e também vê a UAC e a tela bloqueada | É a parte mais difícil de construir, e os testes reiniciam o desktop |
| **C. B em duas etapas** | Primeiro tela, mouse e teclado como programa comum; depois o serviço | Na primeira etapa só funciona com a conta já aberta |

É assim que os programas do gênero fazem. Conferido em 2026-12-10 na documentação do AnyDesk e do RustDesk: instalados, usam um serviço que funciona antes do login; sem instalar, viram programa comum e perdem a UAC (a do AnyDesk diz que a tela fica em branco quando a UAC aparece). Do TeamViewer só foram achados guias de terceiros dizendo que ele também usa um serviço. Nenhuma dessas páginas explica como o serviço faz por dentro.

**Escolha do dono: serviço, sem login automático.** A construção em duas etapas (C) foi proposta minha; ele ouviu e não se opôs. Assim o desktop continua protegido pela senha do Windows, que só ele sabe.

Ressalva registrada: a página da Microsoft sobre a função de captura diz que só um processo com a conta do sistema acessa a área de trabalho segura, e que a captura precisa ser refeita quando o Windows troca de ambiente (lido pelo leitor independente deste design em 2026-12-10). Não há um manual do conjunto (serviço, ajudante dentro da sessão, mouse e teclado nessas telas); para isso só há relatos de outros desenvolvedores. Por isso são os primeiros riscos a validar (R1 e R2). Se falharem, a alternativa é o caminho A, e a decisão volta ao dono.

### 6.3 Quem pode conectar

| Abordagem | Como fica | Preço a pagar |
|---|---|---|
| **1. Só o Tailscale** | Qualquer aparelho da conta do dono conecta direto | Um aparelho roubado e desbloqueado abre o desktop |
| **2. Senha própria do RemDesk** | A página pede uma senha a cada conexão, com limite de tentativas | Uma senha a mais para digitar |
| **3. Aprovar cada aparelho uma vez** | Um aparelho novo precisa ser aprovado; depois entra direto | Não protege contra o aparelho do dono roubado |

**Escolha do dono: 2.** Ficam duas senhas: a do RemDesk e a do Windows. Ele acrescentou que o notebook também tem senha que só ele sabe.

### 6.4 Como a imagem vai do desktop até a página

| Abordagem | Como funciona | Preço a pagar |
|---|---|---|
| **A. Vídeo comprimido pela placa, por uma conexão simples** | A placa comprime a tela como vídeo (H.264). O programa manda por uma conexão comum da página (WebSocket) e o navegador descomprime com o decodificador embutido (WebCodecs). Mouse e teclado voltam pela mesma conexão | Exige página HTTPS. Se a rede perder pacotes, a imagem pode engasgar por instantes, e o ajuste de qualidade é código nosso |
| **B. WebRTC** (a tecnologia de videochamada do navegador) | Feita para vídeo ao vivo; aguenta melhor rede ruim | Biblioteca grande e complicada, mais difícil de testar e de acertar a nitidez do texto |
| **C. Fotos da tela em sequência** | O mais simples | Gasta muita internet e fica lento quando a tela muda; em 2560×1440 não dá fluidez |

**Escolha: A.** É proposta minha; o dono ouviu em 2026-12-10 e não se opôs. A internet dele é boa nas duas pontas e o que ele quer é texto nítido com mouse rápido. A parte que transmite a imagem fica atrás de uma abstração, para B poder entrar depois se a rede ruim virar problema.

### 6.5 De onde vem o HTTPS

| Abordagem | Como funciona | Preço a pagar |
|---|---|---|
| **Certificado do Tailscale** | O Tailscale emite e renova um certificado válido para `desktop-air.tail7bce2d.ts.net` | O dono liga uma chave no painel do Tailscale, e esse nome entra em uma lista pública de certificados (só o nome; ninguém ganha acesso) |
| **Certificado nosso** | O programa cria o próprio certificado | É preciso instalar um arquivo em cada aparelho que controla |

**Escolha do dono em 2026-12-10: certificado do Tailscale**, com o nome atual da máquina.

Quem apresenta o certificado ao navegador é proposta minha (seção 14.3):

| Abordagem | Como funciona | Preço a pagar |
|---|---|---|
| **O próprio programa** | O programa pede o certificado ao Tailscale, escuta só no endereço do desktop no Tailscale e pergunta ao Tailscale local quem é cada aparelho que chega | Mais código nosso (HTTPS e renovação do certificado) e uma regra de firewall |
| **`tailscale serve` na frente** | O Tailscale recebe a conexão HTTPS e repassa ao programa, que escuta em `127.0.0.1`; a identidade vem em cabeçalhos do pedido | Menos código, mas qualquer programa de outra conta deste Windows consegue forjar esses cabeçalhos, ou ocupar a porta local quando o RemDesk não está no ar e receber a senha que o dono digitar |

**Escolha: o próprio programa.** Este desktop tem outras contas do Windows (seção 5), e o serviço terá poderes de sistema. Com o certificado na mão do programa, quem ocupar o lugar dele não consegue se passar por ele: o navegador acusa o certificado errado. O `tailscale serve` fica como alternativa se a validação falhar (R7), com esses limites registrados.

## 7. Como funciona

```
 fora de casa                                      dentro de casa
┌───────────┐  Tailscale  ┌──────────────────┐ pacote de ligar ┌────────────────────────────────┐
│ S25 Ultra │ ──────────► │ S22 (fase 1)     │ ──────────────► │ Desktop                        │
└───────────┘             └──────────────────┘                 │                                │
                                                               │  Tailscale                     │
┌───────────┐  Tailscale: vídeo da tela  ◄──────────────────── │      │ HTTPS, só no endereço   │
│ Notebook  │ ◄──────────────────────────────────────────────► │      │ do Tailscale            │
│(navegador)│  mouse e teclado ──────────────────────────────► │  RemDesk (programa do desktop) │
│           │                                                  │      │                         │
└───────────┘                                                  │  tela, mouse e teclado         │
                                                               └────────────────────────────────┘
```

A imagem vai direto do desktop para o aparelho que controla. Nada passa pelo S22.

**O uso, passo a passo** (aprovado pelo dono em 2026-12-10):

1. No S25, o dono abre a página do S22 e toca em "Ligar".
2. No notebook, abre `https://desktop-air.tail7bce2d.ts.net/` (um favorito) e digita a senha do RemDesk.
3. Aparece a tela de login do Windows. Ele digita a senha do Windows e chega à área de trabalho.
4. Abre o Claude, inicia o que quiser e fecha a aba. Tudo continua rodando.
5. Ao voltar, digita a senha do RemDesk e cai onde deixou.
6. Para desligar, usa o menu Iniciar do próprio Windows, pela tela remota.

### A página

Primeiro, a senha:

```
┌──────────────────────────────────┐
│ RemDesk · DESKTOP-AIR            │
│                                  │
│ Senha  [______________]          │
│          [  Conectar  ]          │
│                                  │
│ Último acesso: hoje, 14:32       │
└──────────────────────────────────┘
```

Depois, a tela:

```
┌──────────────────────────────────────────────────────────────────────────┐
│ RemDesk · DESKTOP-AIR  Monitor 1 ▾  Ctrl+Alt+Del  Bloquear  Tela cheia  ⋯ │
├──────────────────────────────────────────────────────────────────────────┤
│                                                                          │
│             (a tela do desktop, ajustada à janela do navegador)          │
│                                                                          │
└──────────────────────────────────────────────────────────────────────────┘
```

- **Monitor:** troca entre os monitores do desktop. Começa no principal.
- **Ctrl+Alt+Del:** só existe a partir da etapa 2 (seção 8.2).
- **Bloquear:** bloqueia a sessão do Windows.
- **Tela cheia:** a página ocupa a tela toda e, no Chrome e no Edge, as teclas especiais passam a ir para o desktop.
- **⋯:** tamanho real (100%) ou ajustado à janela; painel de diagnóstico (atraso, quadros por segundo, uso de internet); no celular, abrir o teclado.

O que a página diz, sempre com a verdade:

- "Sem contato com o desktop." quando passa 3 s sem notícia do programa. A última imagem fica esmaecida.
- "Outro aparelho assumiu a conexão." quando o dono conecta de outro lugar.
- "Senha incorreta." e, depois de errar demais, "Muitas tentativas. Tente de novo em N s."

O visual além disso fica a critério de quem constrói.

## 8. As peças

O programa do desktop é escrito em Rust, em pacotes novos do mesmo repositório. Como na fase 1, a lógica que não depende do Windows fica separada, para ser testada sem tela nem placa de vídeo.

### 8.1 Etapa 1: programa comum

Um programa que o dono inicia na própria sessão do Windows. Ele:

- **Captura a tela** de um monitor por vez. O Windows oferece uma interface para isso (Desktop Duplication) que só entrega imagem quando algo muda na tela e informa o ponteiro do mouse à parte.
- **Comprime o vídeo** com o compressor da placa (H.264 é o ponto de partida; o formato fica atrás de uma abstração).
- **Injeta mouse e teclado** no Windows.
- **Serve a página, a senha e a conexão** em HTTPS, escutando só no endereço do desktop no Tailscale (`100.111.150.85`). O certificado é o que o Tailscale emite para `desktop-air.tail7bce2d.ts.net`; o programa o pede ao Tailscale e o renova antes de vencer. A chave do certificado fica em arquivo que as outras contas comuns do Windows não conseguem ler.
- **Modo de desenvolvimento:** para os testes neste desktop, o programa iniciado à mão aceita, com uma chave de configuração explícita, servir em `127.0.0.1` sem HTTPS e sem a conferência de identidade (como o `allow_loopback` da fase 1). A senha continua valendo. Esse modo só existe no programa comum, que roda com os poderes de quem o iniciou. **O serviço instalado (etapa 2) ignora essa chave**: nunca serve em `127.0.0.1` e nunca dispensa a identidade. Fora desse modo, conexões vindas do próprio desktop são recusadas.

Limites conhecidos da etapa 1: não enxerga a tela de login, a UAC nem a tela bloqueada, e não digita em janelas abertas "como administrador". Serve para ver a tela funcionando cedo e para medir nitidez e atraso.

### 8.2 Etapa 2: serviço do Windows

O mesmo programa passa a rodar como serviço:

- **Inicia com o Windows**, antes do login, com a conta do sistema. Se o processo cair, o Windows o reinicia.
- **Guarda a rede e a senha.** É o serviço que atende a página e mantém a conexão. Assim a conexão não cai quando alguém entra ou sai da conta.
- **Lança um ajudante dentro da sessão** que está na tela do computador. É o ajudante que captura, comprime e injeta mouse e teclado. Quando a sessão muda (login, saída da conta), o serviço lança um ajudante novo na sessão nova.
- **Acompanha a troca de ambiente.** O Windows mostra a tela de login, a UAC e a tela bloqueada em um ambiente separado do da área de trabalho. O ajudante percebe a troca e passa a capturar e a injetar no ambiente que está à vista. A página mostra a imagem de novo em até 3 s depois de cada troca.
- **Ctrl+Alt+Del.** O Windows não aceita essa combinação vinda de um programa comum. Aceita de um serviço, se uma política do Windows estiver ligada para isso (`SoftwareSASGeneration`). Isso foi lido em 2026-12-10 em um texto da Microsoft e na documentação de outro programa do gênero; a página oficial da função não lista a regra, então é para conferir na hora de construir. Mudar a política exige autorização do dono. Neste desktop o login não pede Ctrl+Alt+Del, então sem a política só se perde o botão.
- **Instalar e desinstalar** são comandos do próprio programa, rodados como administrador com autorização do dono. Desinstalar deixa o Windows como estava: sem o serviço, sem os arquivos e sem a regra de firewall.

Só a sessão física do computador é atendida. Sessões de Área de Trabalho Remota do Windows ficam de fora.

### 8.3 A imagem

- **Resolução nativa** do monitor escolhido. A página ajusta à janela e oferece "tamanho real", com rolagem, para ler texto pequeno.
- **Nada de fila.** O programa comprime sempre a imagem mais recente. Se a conexão não escoa, ele pula quadros e baixa a qualidade.
- **Nitidez com a tela parada.** Quando a tela para de mudar, o programa manda em até 1 s um refinamento: uma imagem com cor completa e qualidade alta, que a página põe no lugar do último quadro de vídeo. O vídeo comprimido reduz a resolução das cores, o que borra as bordas de texto colorido; o refinamento desfaz isso. Com a tela parada, o texto na página tem de estar tão legível quanto no monitor.
- **Tela parada não gasta internet.** Só vai um sinal de vida por segundo.
- **Ao conectar**, a imagem aparece em até 2 s.
- **Enquanto há alguém conectado**, o programa mantém o desktop e os monitores acordados. Ao desconectar, devolve o comportamento normal. Ele não muda as configurações de energia do Windows.

### 8.4 O ponteiro do mouse

O vídeo não leva o ponteiro. O desktop informa à página, à parte, o desenho do ponteiro (seta, mão, cursor de texto), se ele está visível e onde está.

- **No notebook**, a página mostra o ponteiro do próprio notebook com o desenho que o desktop informa. Assim o ponteiro se mexe na hora, sem esperar o vídeo.
- **No celular**, que não tem ponteiro próprio, a página desenha o ponteiro por cima da imagem, na posição que o desktop informa.

Se algum programa esconder o ponteiro, a página acompanha.

### 8.5 Mouse, teclado e toque

- **Mouse:** posição dentro do monitor mostrado, botões esquerdo, direito e do meio, roda vertical e horizontal. A conversão de posição precisa valer para o monitor em coordenadas negativas.
- **Teclado, regra geral:** o que o dono digita no notebook é o que aparece no desktop, mesmo que os dois teclados tenham layouts diferentes. Para isso:
  - tecla que produz um caractere (letra, número, acento, ç) vai como **texto**: o notebook decide o caractere. Isso inclui os caracteres que só saem com a tecla AltGr, que o Windows enxerga como Ctrl+Alt;
  - tecla apertada junto com Ctrl, Alt ou a tecla Windows como atalho (sem produzir caractere) vai como **tecla**;
  - todo o resto (setas, Enter, F1 a F12) também vai como **tecla**, pela posição no teclado.
- **Teclas especiais:** em tela cheia, no Chrome e no Edge, Alt+Tab, Esc e (se o navegador permitir) a tecla Windows vão para o desktop. Fora da tela cheia ficam no notebook. Atalhos do próprio navegador (Ctrl+W, Ctrl+T) só chegam ao desktop em tela cheia.
- **Nenhuma tecla presa.** Quando a página perde o foco ou a conexão cai, o programa solta todas as teclas e botões que estavam apertados.
- **Toque (S25), só o básico:** toque é clique; toque longo é clique com o botão direito; arrastar com dois dedos é a roda do mouse; um botão abre o teclado do celular e o que for digitado vai como texto.

### 8.6 A senha do RemDesk e o registro de acessos

- **O dono define a senha no próprio desktop**, por um comando do programa. Ela nunca é definida pela página, e o agente de IA nunca a vê. Mínimo de 10 caracteres.
- **Fica guardada só como resumo criptográfico lento** (do tipo usado para senhas, que não permite voltar ao texto), em um arquivo que as outras contas comuns do Windows não conseguem ler.
- **É pedida toda vez que a página é aberta.** Se a conexão cair com a página ainda aberta, ela reconecta sozinha sem pedir a senha de novo, por até 5 minutos. As sessões abertas ficam só na memória do programa: se o programa ou o desktop reiniciar, a senha é sempre pedida de novo.
- **Limite de tentativas:** depois de 5 senhas erradas, o programa recusa novas tentativas por 1 minuto; cada novo erro dobra a espera, até 15 minutos. O limite é contado por aparelho do Tailscale: um aparelho que erra não tranca os outros, e o dono não fica preso de fora por causa de tentativas feitas de outro aparelho.
- **Uma conexão por vez.** Uma conexão nova, com a senha certa, derruba a anterior.
- **Registro:** o programa anota em arquivo cada conexão (início, fim e endereço do aparelho no Tailscale) e cada senha errada. A tela de senha mostra o último acesso e, se houver, quantas tentativas erradas ocorreram desde então.

### 8.7 Etapa 3: o link na página do S22 e a correção do filtro de acesso

Depois do aceite da fase 1 (não antes de 2026-12-17, 13:35). As duas mudanças vão na mesma reinstalação do app do S22.

**O link:**

- Cada máquina da lista do S22 ganha um campo opcional, "endereço de controle", editado na tela do app.
- Na página do S22, a máquina com esse campo preenchido mostra um link "Conectar" quando está "ligado".
- A sonda por ping continua como está. Entre o desktop responder ao ping e o serviço do RemDesk ficar pronto passam alguns segundos; se o dono tocar cedo demais, a página do desktop não abre e ele tenta de novo.

Até essa etapa, o dono usa o favorito.

**A correção do filtro de acesso** (decidida pelo dono em 2026-12-10):

- Hoje o agente do S22 escuta em todas as redes do aparelho e decide quem entra só pelo endereço de origem da conexão. A revisão da fase 1 apontou que um aparelho mal-intencionado, já dentro da rede de casa, poderia forjar um endereço das faixas do Tailscale. Não foi testado se o ataque funciona de fato.
- **O que tem de valer depois da correção:** um aparelho da rede de casa que forje um endereço do Tailscale não consegue abrir a página nem mandar ligar.
- **Primeiro passo: testar se o ataque funciona hoje**, com a mesma prova do risco R7, apontada para o S22 (notebook no Wi-Fi de casa, Tailscale desligado, usando como seu um endereço do Tailscale). É possível que o próprio Android já impeça, porque a resposta a um endereço do Tailscale sai pelo túnel e não volta para quem forjou. O teste só manda conexões ao S22; não reinstala nem reinicia nada, mas fica para depois de 2026-12-17 mesmo assim.
- **A técnica da correção fica a critério de quem constrói, depois desse teste.** As duas anotadas no `AGENTS.md` (aceitar só o que chegou pelo endereço do S22 no Tailscale, ou escutar só nesse endereço) **não foram conferidas**: no Android, uma conexão para o endereço do Tailscale pode chegar pelo Wi-Fi, e nesse caso conferir o endereço de destino não basta; o que conta é por qual rede a conexão entrou. Se o teste mostrar que o ataque já não funciona, a correção pode se resumir a uma defesa a mais e ao registro da prova.
- Se o S22 estiver sem Tailscale, o agente não atende ninguém, e a notificação e a tela do app dizem isso.
- Os comportamentos do aceite da fase 1 continuam: pelo Tailscale a página abre; pelo IP do Wi-Fi de casa, recusa.

## 9. Interface

HTTPS e WebSocket seguro, servidos no endereço do desktop no Tailscale. Como na fase 1, as mensagens não dependem do Tailscale: o que depende dele (quem é o aparelho) fica em uma camada fina na entrada.

| Chamada | O que faz |
|---|---|
| `GET /` | Devolve a página |
| `POST /api/login` | Recebe a senha. Certa: abre a sessão. Errada: 401. Bloqueada por tentativas: 429, com o tempo de espera |
| `GET /api/session` (WebSocket) | A conexão de trabalho. Só com sessão aberta |

Pela conexão de trabalho passam:

- **Do desktop para a página:** configuração do vídeo; quadros de vídeo; desenho, visibilidade e posição do ponteiro; lista de monitores; tipo de tela à vista (área de trabalho, ou tela de login/UAC/bloqueio); sinal de vida a cada 1 s; medição de atraso; aviso de "outro aparelho assumiu".
- **Da página para o desktop:** movimento, botões e roda do mouse; tecla apertada e solta; texto; troca de monitor; pedido de quadro completo; ações (Ctrl+Alt+Del, bloquear); sinal de vida.

**Medição de atraso.** O número do painel de diagnóstico e dos testes de aceite é a soma de duas parcelas:

- **ida do comando:** metade do tempo de ida e volta da conexão, medido pelo sinal de vida;
- **volta da imagem:** para cada quadro de vídeo, o tempo entre a captura no desktop e o quadro aparecer na página. Cada quadro leva a hora da captura, e os relógios dos dois lados são acertados pelo sinal de vida.

A mediana é calculada sobre os quadros recebidos enquanto a tela muda. O tempo que o próprio programa em uso leva para reagir não entra na conta.

O formato exato das mensagens fica a critério de quem constrói.

## 10. Segurança

**As barreiras, de fora para dentro:**

1. **A rede do Tailscale.** O que tem de valer: só chega ao programa quem veio pela rede do Tailscale do dono. Um aparelho da rede de casa não chega, **nem forjando um endereço do Tailscale**. Os meios previstos são três: o programa escuta só no endereço do desktop no Tailscale; a regra de firewall libera a porta só na interface do Tailscale; e a resposta a um endereço do Tailscale sai sempre pelo túnel, nunca pela rede de casa, então quem forja o endereço não recebe resposta e a conexão não se completa. **Nenhum dos três foi testado nem conferido na documentação**; a prova está no risco R7.
2. **A identidade no Tailscale.** Para cada conexão que chega, o programa pergunta ao Tailscale deste desktop de quem é o aparelho daquele endereço. O programa recusa a conexão se o Tailscale não reconhecer o aparelho, se o login for diferente do login do dono (gravado na instalação) ou se a conexão vier do próprio desktop. Atenção: essa consulta parte do endereço de origem; ela diz de quem é o endereço, não prova por onde a conexão chegou. Quem garante o caminho é a barreira 1. As duas juntas são a resposta, no desktop, ao limite apontado na revisão da fase 1.
3. **A senha do RemDesk** (seção 8.6).
4. **A senha do Windows**, quando a sessão está na tela de login ou bloqueada.

**O que cada barreira não cobre:**

- **Sessão deixada aberta.** O dono decidiu que fechar a página não bloqueia o Windows. Nesse estado a barreira 4 não existe; a senha do RemDesk é a que vale. O botão "Bloquear" existe para quando ele quiser.
- **Programas e contas do próprio desktop.** Existem outras contas neste Windows (`admin` e as duas de ferramentas de IA), e o serviço tem poderes de sistema: sem cuidado, ele seria um caminho para uma conta comum controlar a sessão do dono. Três cuidados: conexões vindas do próprio desktop são recusadas, então um programa local nem chega à conferência de senha; os arquivos da senha e da chave do certificado não são legíveis por contas comuns; e um programa que ocupe a porta quando o RemDesk não está no ar não tem o certificado, então o navegador do dono acusa o erro. **Se o navegador avisar que o certificado do endereço do desktop é inválido, o dono não deve prosseguir nem digitar a senha.** Limite conhecido: uma conta com poderes de administrador neste Windows consegue tudo, com ou sem o RemDesk.
- **Páginas maliciosas** abertas no navegador de um aparelho do dono não conseguem comandar o programa: ele confere `Host` e `Origin` em todo pedido, como na fase 1, e as chamadas que mudam estado exigem a sessão aberta pela senha.
- **O S22 está na mesma rede do Tailscale e não tem bloqueio de tela.** Quem pegar o S22 alcança a tela de senha do RemDesk. Só a tela de senha, e as tentativas erradas feitas dele só bloqueiam o próprio S22.
- **Aparelhos marcados com "tag" no Tailscale** não têm dono para o Tailscale informar; são recusados. Hoje o dono não tem nenhum.
- **Senha salva no navegador.** Se o dono salvar a senha do RemDesk no navegador do notebook, ela deixa de proteger contra o notebook roubado e desbloqueado. Recomendação: não salvar.
- **A conta `admin`.** Se ela não tiver senha, a barreira 4 não vale na tela de login. Pendência do dono (seção 15).

**Outros pontos:**

- A página do desktop não pode ser mostrada dentro de uma moldura por outro site, como na fase 1.
- O tráfego viaja cifrado duas vezes: pelo HTTPS e pelo túnel do Tailscale.
- Nada é exposto na internet. O `tailscale funnel` (que publicaria a página para fora) nunca é ligado.

## 11. Riscos a tirar do caminho primeiro

Antes de construir o produto, validar com o teste mais barato possível. "Agente" quer dizer que o agente de IA roda e lê o resultado sozinho; "dono" quer dizer que o teste trava, reinicia ou depende de outro aparelho.

| # | Risco | Como validar | Quem |
|---|---|---|---|
| R1 | Um processo com poderes de sistema não consegue capturar a tela bloqueada e a UAC | Protótipo descartável: um programa mínimo, lançado com a conta do sistema dentro da sessão, grava uma imagem a cada 2 s. O dono bloqueia a tela (Win+L), desbloqueia e abre algo que peça permissão. O agente confere as imagens | Dono e agente juntos; pede autorização para lançar o programa |
| R2 | Esse processo não consegue injetar mouse e teclado nessas telas, ou o campo de senha não aceita caracteres enviados como texto (seção 8.5) | Mesmo protótipo: na tela bloqueada, ele move o mouse e digita no campo de senha uma frase de teste (não a senha verdadeira), primeiro como texto e depois como teclas; o dono aperta o "olho" do campo e o agente confere a imagem. Na UAC, ele clica em "Não" | Dono e agente juntos |
| R3 | A tela de login logo depois de ligar não é capturável, ou o compressor da placa não funciona antes do login, ou o Windows sobe sem tela nenhuma quando os monitores estão como o dono costuma deixar | Protótipo de serviço mínimo que grava imagens e comprime alguns quadros desde a inicialização. O dono deixa os monitores como ficam quando ele está fora, desliga o desktop, liga pela página do S22, espera 2 minutos na tela de login e entra; o agente lê os arquivos depois | Dono (desliga e liga o desktop) |
| R4 | O Tailscale não conecta na tela de login, mesmo no modo "sem supervisão" (há relatos de falha), ou o programa não consegue servir o HTTPS e identificar o aparelho antes do login | O dono liga o modo "sem supervisão" antes do teste do R3. No mesmo teste, antes de entrar na conta, ele abre no S25 o endereço HTTPS do desktop: o protótipo do R3 responde uma página mínima que mostra o login que o Tailscale informou | Dono, no mesmo teste do R3 |
| R5 | O compressor da placa não entrega vídeo com atraso baixo a partir do programa | Protótipo: capturar e comprimir a tela por 30 s, gravar em arquivo e medir o tempo por quadro | Agente |
| R6 | O navegador não descomprime esse vídeo, ou o texto fica borrado mesmo com o refinamento da seção 8.3 | Página de teste em `127.0.0.1` neste desktop; depois o dono olha no notebook e julga a nitidez, com a tela parada e rolando um texto | Agente; depois o dono |
| R7 | O programa não consegue obter o certificado do Tailscale, escutar só no endereço do Tailscale ou saber pelo Tailscale quem é o aparelho; ou um aparelho da rede de casa consegue alcançar a porta, mesmo forjando um endereço do Tailscale | Depois de o dono ligar o HTTPS: um servidor mínimo que pede o certificado, escuta no endereço do Tailscale e mostra o que o Tailscale responde sobre quem chegou. O dono abre pelo S25. Prova contra a rede de casa, com o notebook no Wi-Fi de casa e o Tailscale desligado, guiada pelo agente: (a) mandar a conexão para o endereço do desktop no Tailscale passando pelo endereço dele na rede de casa; (b) o mesmo, com o notebook usando como seu o endereço do S25 no Tailscale. As duas têm de falhar, e o registro do servidor mínimo não pode mostrar conexão aceita | Agente e dono; pede autorização para a regra de firewall e para os ajustes temporários de rede no notebook |
| R8 | Com os monitores de casa desligados no botão, ou dormindo, com a sessão já aberta, o Windows fica sem tela para capturar | Com o protótipo do R5 rodando, o dono põe os dois monitores no estado em que costuma deixá-los por um minuto e volta; o agente confere se os quadros continuaram. O caso de ligar o desktop já com os monitores assim está no R3 | Dono e agente juntos |
| R9 | Em tela cheia, o navegador não entrega Alt+Tab ou a tecla Windows à página | Página de teste que mostra as teclas recebidas; o dono testa no notebook, no Chrome e no Edge | Dono |
| R10 | Texto injetado como caractere chega errado em algum programa que o dono usa (Claude, terminal) | Protótipo que digita uma frase com acentos em cada programa, com o dono olhando | Dono e agente juntos |
| R11 | De fora de casa, o atraso ou a velocidade de envio da internet de casa não dão uma imagem usável | Com a etapa 1 pronta, o dono usa pelo notebook no 4G/5G do celular e lê o painel de diagnóstico; `tailscale ping` diz se o caminho é direto ou por retransmissão | Dono |

O que acontece se falhar:

- **R1, R2 ou R3:** o caminho do serviço não serve. A alternativa é o login automático com programa comum (abordagem A da seção 6.2), e a decisão volta ao dono. Exceção: se no R2 só o envio como texto falhar, nas telas de login, bloqueio e UAC tudo passa a ir como tecla, pela posição, e a página avisa que ali vale o layout do teclado do desktop.
- **R4:** investigar; se não houver jeito, a alternativa também passa pelo login automático, e a decisão volta ao dono.
- **R5 ou R6:** trocar de compressor ou de formato de vídeo; em último caso, reabrir a escolha da seção 6.4. Para o texto borrado em movimento, trocar de formato pode não resolver: a redução das cores vem do modo de compressão, e o modo com cor completa depende do que o notebook consegue descomprimir. O refinamento com a tela parada é o que garante a leitura.
- **R7:** se o problema for o certificado, a escuta ou a identidade, a alternativa é o `tailscale serve` na frente do programa (seção 6.5), com os limites dele registrados, e a decisão volta ao dono. Se a prova contra a rede de casa falhar, o desenho da barreira 1 precisa de outro meio antes de qualquer coisa ser construída, e isso também volta ao dono.
- **R8, ou a parte dos monitores do R3:** deixar os monitores dormindo em vez de desligados; se nem assim, um adaptador que simula monitor (custa pouco) ou os monitores virtuais já instalados. Decisão do dono.
- **R9:** os atalhos que não chegam viram botões na página.
- **R10:** aquele programa recebe as teclas pela posição, com um aviso sobre layouts diferentes.
- **R11:** ajustar qualidade e resolução; se a causa for retransmissão, investigar a rede.

Os riscos R1 a R4 são da etapa 2, mas são validados no começo, antes da etapa 1 ser construída: se falharem, o desenho muda.

## 12. Etapas de construção

| Etapa | O que entrega | Depende de |
|---|---|---|
| 0 | Riscos da seção 11 validados com protótipos descartáveis | Dono ligar o HTTPS e o modo "sem supervisão" no Tailscale; autorizações pedidas na hora |
| 1 | Programa comum: página, senha, tela, mouse e teclado, com a conta do Windows já aberta | Etapa 0 |
| 2 | Serviço: inicia com o Windows; tela de login, UAC e tela bloqueada; Ctrl+Alt+Del; instalar e desinstalar | Etapa 1 |
| 3 | No S22: link "Conectar" na página e correção do filtro de acesso | Aceite da fase 1 concluído (não antes de 2026-12-17, 13:35) |

Os protótipos da etapa 0 são descartáveis: não viram produto.

## 13. Como saber que está pronto

Os testes marcados **(dono)** travam a sessão, reiniciam o desktop ou precisam de outro aparelho; o agente de IA não consegue rodá-los. O dono faz e relata.

**Etapa 1:**

1. **(dono)** Notebook no Wi-Fi de casa, com Tailscale: abrir o endereço, digitar a senha, ver a tela, clicar e digitar. O painel de diagnóstico mostra atraso mediano de até 80 ms.
2. **(dono)** Notebook fora de casa (4G/5G): o mesmo. O atraso mediano fica em até 80 ms mais o tempo de ida e volta da rede. O dono julga se o texto está nítido e o mouse confortável; o julgamento dele é o critério final.
3. Pelo IP do desktop na rede de casa, a porta não responde. Uma conexão feita do próprio desktop ao endereço dele no Tailscale é recusada. **(dono)** De um aparelho com o Tailscale desligado, o endereço não abre.
4. Cinco senhas erradas de um aparelho levam ao bloqueio temporário daquele aparelho, e a senha certa vinda dele durante o bloqueio também é recusada. Outro aparelho continua entrando com a senha certa.
5. Conectar de um segundo aparelho derruba o primeiro, que mostra o aviso.
6. **(dono)** Iniciar um trabalho, fechar a aba, reconectar minutos depois: o trabalho continuou e a tela está onde ficou.
7. Trocar de monitor mostra o outro monitor, e o clique cai no lugar certo nos dois.
8. **(dono)** Do notebook, digitar "ação, é, ã, ç, à" no Bloco de Notas e no Claude: chega igual.
9. Tirar o foco da página com o Ctrl apertado não deixa o Ctrl preso no desktop.
10. Derrubar o programa faz a página mostrar "Sem contato com o desktop." em até 5 s.
11. **(dono)** No S25: abrir a página, ver a tela, tocar para clicar e digitar uma palavra pelo teclado do celular.
12. Os testes automáticos passam: regras da senha e do limite de tentativas por aparelho, uma conexão por vez, recusa de aparelho sem identidade, de outro login e do próprio desktop, conversão de posição do mouse (inclusive coordenadas negativas), tabela de teclas, regra de "nada de fila" e leitura e escrita das mensagens.

**Etapa 2:**

13. **(dono)** Desktop desligado. Ligar pela página do S22, abrir a página do desktop pelo notebook fora de casa: a tela de login aparece. Digitar a senha do Windows: a área de trabalho aparece.
14. **(dono)** Abrir algo que peça permissão: a janela aparece na página e dá para responder.
15. **(dono)** Botão "Bloquear": a tela bloqueada aparece; desbloquear de longe funciona.
16. **(dono)** Sair da conta pelo menu do Windows: a tela de login aparece em até 10 s, sem a página pedir a senha do RemDesk de novo.
17. **(dono)** Reiniciar pelo menu do Windows: a página mostra "Sem contato" e, quando o serviço volta, volta a responder sozinha, pede a senha do RemDesk de novo e mostra a tela de login.
18. **(dono)** Três dias seguidos com o desktop ligado sem o serviço cair (lido no registro do programa e no histórico de serviços do Windows).
19. Desinstalar remove o serviço, os arquivos e a regra de firewall.

**Etapa 3:**

20. **(dono)** Na página do S22, com o desktop "ligado", o link "Conectar" abre a página do desktop.
21. **(dono, guiado pelo agente)** No S22, depois da correção do filtro: pelo Tailscale a página abre e o pedido de ligar funciona; pelo IP do Wi-Fi de casa, recusa, como hoje; e a prova do ataque (notebook no Wi-Fi de casa, Tailscale desligado, usando como seu um endereço do Tailscale) não consegue abrir a página nem mandar ligar. Os testes automáticos da regra nova passam.

## 14. Decisões, para o dono conferir

O dono aprovou o documento inteiro em 2026-12-10, o que inclui as propostas das seções 14.2 e 14.3. A aprovação não autoriza instalar nem configurar nada: cada instalação, regra de firewall e teste que reinicia o desktop é pedido na hora.

### 14.1 Ditas ou escolhidas pelo dono em 2026-12-10

1. O uso é o da seção 1: notebook como controle principal, S25 para ligar, trabalhos pesados deixados rodando.
2. A conexão continua pelo Tailscale, instalado em cada aparelho que controla.
3. Sem login automático do Windows.
4. O RemDesk inicia junto com o Windows, como serviço.
5. Senha própria do RemDesk, além da senha do Windows.
6. HTTPS com o certificado do Tailscale, com o nome atual da máquina.
7. Som, arquivos e área de transferência (inclusive copiar e colar texto) ficam fora.
8. Quando ele está fora, os monitores de casa ficam ligados, dormindo.
9. O filtro de acesso do S22 (limite apontado na revisão da fase 1) é corrigido na etapa 3, junto com o link, depois de 2026-12-17.

### 14.2 Propostas minhas que o dono ouviu em 2026-12-10

Os itens 10 a 17 ele aceitou com "é isso aí, perfeito". Os itens 18 a 20 ele ouviu e não se opôs.

10. Um monitor por vez, começando pelo principal, com botão para trocar.
11. Fechar a página não bloqueia o Windows; há um botão "Bloquear".
12. Sem botão de desligar na página; usa-se o menu do Windows.
13. Teclas especiais só em tela cheia, no Chrome ou no Edge.
14. Uma conexão por vez; a nova derruba a anterior.
15. Os monitores de casa continuam mostrando tudo.
16. O link na página do S22 vem depois de 2026-12-17.
17. No celular, só o básico.
18. O serviço é construído em duas etapas: primeiro programa comum, depois serviço (abordagem C da seção 6.2).
19. O vídeo é comprimido pela placa e vai por uma conexão simples da página (abordagem A da seção 6.4).
20. O trabalho fica no ramo `fase2-controle`, criado a partir do `main`.

### 14.3 Propostas minhas que o dono ainda não ouviu

Estas ele precisa conferir ao ler.

21. **O próprio programa cuida do HTTPS**, com o certificado do Tailscale, escutando só no endereço do Tailscale e perguntando ao Tailscale quem é cada aparelho (seção 6.5). Motivo: um programa de outra conta deste Windows não consegue se passar pelo RemDesk nem forjar quem está conectando. Preço: mais código nosso e uma regra de firewall, que pede autorização. O `tailscale serve` na frente, mais simples, fica como alternativa. O leitor independente apontou esse problema; a primeira versão deste documento usava o `tailscale serve`.
22. **O programa só atende o login do dono no Tailscale**, e recusa conexões vindas do próprio desktop. Se um dia ele compartilhar o desktop com outra conta do Tailscale, essa conta não entra.
23. **Regras da senha:** mínimo de 10 caracteres; definida só no desktop; pedida a cada abertura da página; reconexão sem senha por até 5 minutos com a página aberta; bloqueio depois de 5 erros, de 1 a 15 minutos, contado por aparelho.
24. **Registro de acessos** em arquivo, e "último acesso" na tela de senha.
25. **O ponteiro é o do notebook**, com o desenho do desktop, para responder na hora.
26. **Teclado misto:** caracteres vão como texto, atalhos vão como tecla. Preço: algum programa pode estranhar o texto (risco R10).
27. **Toque no celular:** toque é clique, toque longo é botão direito, dois dedos é a roda, e um botão abre o teclado.
28. **Resolução nativa**, com ajuste à janela e opção de tamanho real; e, com a tela parada, uma imagem de refinamento com cor completa, para o texto ficar tão legível quanto no monitor.
29. **O desktop não dorme enquanto há alguém conectado.** Depois de desconectar, vale a configuração do Windows; se o Windows estiver ajustado para suspender por ociosidade, um trabalho deixado rodando pode ser interrompido (pendência do dono, seção 15).
30. **Painel de diagnóstico** na página, com atraso, quadros por segundo e uso de internet.
31. **Metas de atraso:** até 80 ms em casa; fora, 80 ms mais a ida e volta da rede. O julgamento do dono é o critério final.
32. **Botão Ctrl+Alt+Del depende de uma política do Windows** que só muda com autorização dele. Sem ela, o botão não existe; o login deste desktop não precisa dele.
33. **A sonda da fase 1 continua por ping.** O design da fase 1 anotava que o programa do desktop avisaria que está no ar; isso fica para depois. Na etapa 3 o S22 ganha o campo de endereço, o link e a correção do filtro.
34. **Só Chrome e Edge** são garantidos.
35. **Nenhuma dependência com licença GPL ou AGPL.** O vídeo usa o compressor da placa, que faz parte do driver.
36. **Aceite da etapa 2 com três dias sem o serviço cair** (na fase 1 foram sete).
37. **O protótipo dos riscos R1 a R3 roda com poderes de sistema neste desktop.** É descartável e é removido depois; cada execução pede autorização.

## 15. O que o dono precisa fazer

- **Ligar os certificados HTTPS** no painel do Tailscale (o agente guia na hora).
- **Instalar o Tailscale no notebook**, com a mesma conta, e usar o Chrome ou o Edge.
- **Conferir a conta `admin` do Windows:** se é dele, se tem senha, e se pode ser desativada.
- **Conferir a suspensão por ociosidade** do Windows, para um trabalho deixado rodando não ser interrompido.
- **Escolher a senha do RemDesk** e digitá-la no desktop quando o programa pedir. Não salvar no navegador.
- **Ligar o modo "executar sem supervisão"** do Tailscale no desktop, já na etapa 0 (o agente guia na hora).
- **Autorizar, quando chegar a hora:** a regra de firewall para a porta do RemDesk na interface do Tailscale; os protótipos da etapa 0; a instalação do serviço; a política do Ctrl+Alt+Del, se quiser o botão.
- **Se o navegador acusar certificado inválido** no endereço do desktop, não prosseguir nem digitar a senha.
- **Fazer os testes marcados (dono)** nas seções 11 e 13 e contar o resultado.
- **Desativar a expiração da chave do desktop** no Tailscale (expira em 2027-06-07).
- **Dizer, quando puder:** a resolução da tela do notebook, se ele é Windows e se o teclado tem a tecla ç. Ajuda a ajustar a nitidez e a conferir o teclado; os testes no notebook também mostram.

## 16. Fica a critério de quem constrói

- Organização e nomes dos pacotes Rust, e o que é reaproveitado do núcleo da fase 1 (por exemplo, a conferência de `Host` e `Origin`).
- Qual interface usar para o compressor da placa, e os ajustes dele.
- Como o serviço e o ajudante conversam, e como o ajudante é lançado na sessão.
- Como bloquear a sessão a pedido do botão.
- Formato das mensagens, porta (a 443 deixa o endereço sem número de porta), nome e lugar dos arquivos de configuração e de registro.
- Como o programa pede e renova o certificado e como pergunta ao Tailscale quem é o aparelho (o Tailscale oferece um comando e uma interface local para os dois).
- Algoritmo do resumo da senha, entre os próprios para senhas.
- Como o programa ajusta a qualidade à rede.
- Visual da página, dentro do esboço da seção 7.
- Bibliotecas, respeitada a regra de licenças (item 35).

Atenções para quem constrói:

- A posição do mouse precisa considerar a escala de tela do Windows (DPI) de cada monitor.
- Se o HDR estiver ligado em um monitor, as cores capturadas podem sair lavadas; conferir.
- Vídeo protegido (alguns serviços de streaming) aparece preto na captura; é esperado.
- A versão do Windows deste desktop (10.0.26300) é de prévia; comportamentos de sessão e de captura podem mudar com atualizações.
- A lógica da página não terá teste automático, como na fase 1; quem mexer nela repete a conferência à mão.

## 17. Anotado para depois

Nada disto é construído agora.

- Área de transferência, começando por copiar e colar texto. É o que deve fazer falta primeiro.
- Som e transferência de arquivos.
- O programa do desktop avisar o S22 de que está pronto, para a página do S22 mostrar "pronto para conectar".
- WebRTC, se a rede ruim virar problema.
- Conforto no celular.
- Dois monitores ao mesmo tempo, e ajustar a resolução do desktop à tela de quem controla.
- Acesso sem Tailscale no aparelho que controla, se o computador da empresa virar necessidade.
- Se o RemDesk travar por completo, o dono não tem como reiniciar o desktop de longe: a fase 1 só liga. Um jeito de forçar o reinício fica em aberto.
