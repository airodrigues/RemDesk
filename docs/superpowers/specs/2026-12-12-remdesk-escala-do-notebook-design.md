# RemDesk: escala do desktop ajustada à tela do notebook — design

Data: 2026-12-12. Situação: **aprovado pelo dono em 2026-12-12** ("Aprovo"). A aprovação não autoriza instalar nada: reinstalar o serviço é pedido na hora.

## Por que

O notebook do dono tem tela 2560×1600 com escala do Windows em 150%. O monitor principal do desktop é 2560×1440 com escala 100%. No "tamanho real" da página (1 ponto do desktop = 1 ponto da tela do notebook), a letra do desktop sai com 2/3 do tamanho da letra do notebook. Hoje ele usa "Ampliar 125%/150%", que estica a imagem: a letra fica maior, mas um pouco borrada, e a tela deixa de caber (precisa rolar).

O dono pediu "ajustar a resolução do desktop à tela de quem controla". Na conversa ficou claro que o que ele quer é: **usando o desktop pelo notebook, a tela do desktop parecer a do próprio notebook — letra do mesmo tamanho, nítida, cabendo sem rolar.** Baixar a resolução não dá isso (a página continua esticando a imagem); mudar a **escala** do Windows dá.

## Objetivos

- Ao conectar pelo notebook, os dois monitores do desktop passam à escala do notebook (150%), sem mudar a resolução.
- Com isso, no "tamanho real", o monitor principal (2560 de largura) cabe ponto por ponto na largura do notebook (2560), e a letra tem o tamanho da letra do notebook, nítida.
- Ao fim da sessão, o desktop volta exatamente à escala de antes.
- Se algo der errado (programa travou, desktop reiniciou), o desktop volta à escala de antes sozinho, assim que der.

## Decidido pelo dono na conversa

- Só o notebook (e computadores) ajusta; o S25 fica como hoje.
- Os dois monitores são ajustados juntos, ao conectar.
- A escala volta quando a sessão termina de verdade, não a cada queda curta.
- Caminho 1 (escala do Windows), depois do teste rápido.
- Botão de ligar e desligar no menu ⋯ e item "Encerrar sessão".

## Fora do escopo

- **S25 (celular):** nada muda; o desktop fica como está hoje (decisão do dono).
- Mudar a resolução física dos monitores.
- Monitor virtual.
- Reabrir programas antigos que fiquem borrados depois da troca.

## Anti-objetivos

- O desktop ficar ajustado para sempre (por exemplo, o dono chegar em casa dias depois e achar tudo em 150%).
- Uma queda curta da internet fazer as janelas do desktop mudarem de tamanho duas vezes.
- Mexer na escala de outra conta do Windows que não a que estava em uso quando o ajuste foi feito.

## Abordagens (escolha do dono: 1)

1. **Mudar a escala do Windows nos monitores** (resolução igual). Letra grande e nítida; cabe no notebook. Custo: o Windows não tem um jeito oficial de um programa mudar a escala; existe um não documentado (abaixo), que uma atualização do Windows pode quebrar. Programas antigos ficam borrados até serem reabertos. Os monitores de casa mostram tudo maior enquanto o dono usa. **Escolhida.**
2. **Baixar a resolução** (jeito oficial, `ChangeDisplaySettingsEx`). Cabe, mas a letra continua borrada (a página estica). Não atende ao objetivo.
3. **Monitor virtual em 2560×1600 com 150%.** Encaixe perfeito e monitores de casa intactos, mas exige instalar um driver de vídeo (de terceiros, ou nosso, que precisa de assinatura) e mover janelas para ele. O mais trabalhoso e arriscado.

## O que o teste rápido mostrou (2026-12-12, com o ok do dono)

Programa de teste descartável (PowerShell + C#, na pasta temporária da sessão), rodando como programa comum na conta do dono:

- A interface não documentada `DisplayConfigGetDeviceInfo` / `DisplayConfigSetDeviceInfo`, com os tipos de pedido **−3 (ler escala)** e **−4 (gravar escala)**, funciona neste Windows (11 Pro, 10.0.26300). Os monitores e seus identificadores vêm de `QueryDisplayConfig` (caminhos ativos); o nome `\\.\DISPLAYn` vem do pedido tipo 1 (nome da origem).
- A escala é dada **relativa à recomendada** do monitor. A escada de valores do Windows é 100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500 %; a recomendada fica no índice `−mínimo_relativo`.
- Lido: **monitor 1** (principal, 2560×1440): recomendada 100%, atual 100% (relativo 0), aceita de 100% a 225%. **Monitor 2** (1920×1200): recomendada 150%, aceita de 100% a 200%; o valor relativo guardado é **−4**, abaixo do mínimo (−2), e o Windows o trata como 100%. Por isso a volta grava **o valor relativo cru que estava antes**, não a porcentagem.
- Os dois monitores foram a 150% (código 0) e **valeu na hora, sem sair da conta**: um programa sem ciência de escala passou a ver 1707×960 e 1280×800. A foto da tela, 5 s depois, mostrou o app do Claude e a barra de tarefas redesenhados nítidos em 150%.
- A volta (relativo 0 e −4) também deu código 0, e as medidas voltaram a 2560×1440 e 1920×1200.

**Não provado ainda** (vira o primeiro passo do plano): fazer a troca num processo aberto pelo serviço com a conta do dono (o caminho do produto, abaixo); trocar com a sessão bloqueada; se o valor fica gravado depois de reiniciar (pelo que o agente conhece, fica: é o mesmo ajuste da tela de Configurações, guardado na conta do usuário — por isso este design trata a troca como permanente até ser desfeita); Chrome e terminal (só o Claude e a barra de tarefas foram vistos).

## Como funciona

### Quem pede e quanto

- A página, ao abrir a conexão de trabalho, manda `{"t":"scale","dpr":<devicePixelRatio>,"touch":<pointer coarse>}`. Manda de novo se o `devicePixelRatio` mudar (janela levada para outra tela, zoom do Chrome).
- **Celular não ajusta:** com `touch: true` (a mesma detecção de toque que a página já usa) não há ajuste. Isso cobre o S25.
- **Escala alvo:** o maior degrau da escada do Windows que não passa de `dpr × 100` (arredondado), limitado ao máximo aceito por cada monitor. Notebook (dpr 1,5) → 150%. Com zoom do Chrome em 110% (dpr 1,65) → ainda 150%. Computador com escala 100% (dpr 1) → nada a fazer.
- **Nunca abaixo da de antes:** a alvo é comparada com a escala **de antes do ajuste** (a do arquivo, se houver; senão a atual). Se a de antes já for igual ou maior, aquele monitor fica (ou volta) na de antes. Se outro computador assumir pedindo uma escala diferente (por exemplo 125% depois de 150%), o monitor vai **direto** para a nova, numa troca só, sem passar pela de antes.
- Vale para os dois monitores ao mesmo tempo (decisão do dono), cada um limitado ao que aceita.

### Quando volta (decisão do dono: quando a sessão termina de verdade)

A escala volta à de antes quando:

1. a sessão termina: **5 minutos sem a página reconectar** (o mesmo prazo de hoje para voltar sem senha). Isso precisa de um relógio próprio: hoje uma sessão vencida só é apagada na tentativa seguinte;
2. outro aparelho assume a conexão e não pede ajuste (o S25, por exemplo); se o novo aparelho pedir o mesmo ajuste, nada muda;
3. o dono desliga pelo menu ⋯ ("Escala do notebook: ligada/desligada"); religar aplica de novo;
4. o dono usa o item novo **"Encerrar sessão"** do menu ⋯ (abaixo);
5. o serviço é parado (desinstalar, reinstalar, "Parar" do Windows).

Queda curta da conexão, reconexão sozinha e troca de monitor na página **não** mexem na escala.

### Como volta mesmo se algo der errado

- **Antes de mudar**, o serviço grava `C:\ProgramData\RemDesk\escala-antes.json` com: a conta (SID) em que o ajuste foi feito e, para cada monitor tocado, a identificação estável do monitor e o valor relativo cru de antes. **Se o arquivo já existir, não é regravado** (o "antes" verdadeiro é o mais antigo). O arquivo é apagado só depois de uma volta que deu certo em todos os monitores nele.
- **Regra de conserto:** sempre que existe o arquivo, não há sessão de RemDesk querendo ajuste, e a conta do arquivo está entrada no Windows, o serviço faz a volta — **também com o desktop bloqueado** (na cortina do relógio ou no campo do PIN), para o dono não chegar em casa e ver as janelas pularem. Se o Windows recusar a troca com o desktop bloqueado, ela é tentada de novo a cada troca de ambiente e de sessão, e no máximo a cada 30 s, até dar certo (no pior caso, quando o dono desbloquear). Isso é conferido quando o serviço sobe, quando a sessão termina, quando muda a sessão do Windows (alguém entra na conta) e quando muda o ambiente à vista. Assim: travou → volta ao subir de novo; desktop reiniciou → volta quando o dono entrar na conta (na tela de login, sem ninguém na conta, não há o que voltar).
- **Respeitar mudança feita à mão:** o arquivo guarda também o valor que o RemDesk aplicou. Antes de voltar, o processo lê a escala atual de cada monitor; se ela não for a aplicada (o dono mudou em Configurações durante o ajuste), aquele monitor fica como o dono deixou. O arquivo é apagado do mesmo jeito.
- **Identificação do monitor:** algo que sobrevive a um reinício (o caminho do aparelho do monitor, `monitorDevicePath`, do pedido "nome do alvo"), não o identificador da placa de `QueryDisplayConfig`, que muda a cada reinício. Escolha final de quem constrói.
- Monitor do arquivo que não existe mais é pulado (e anotado no registro); os outros voltam.

### Quem faz a troca

- A escala é um ajuste **da conta do dono**, e o serviço roda com a conta do sistema. A troca é feita por um processo curto, `remdesk display-scale`, que o serviço abre na sessão da tela **com a conta do dono** (o mesmo caminho do `remdesk clip-reader` dos arquivos), recebendo o que fazer pela linha de comando ou por entrada padrão, e devolvendo o resultado (escala lida antes, códigos) pela saída padrão.
- Na tela de login (ninguém na conta) e nas telas de senha (`Winlogon`), nada é aplicado. Se o dono bloqueia o desktop com o ajuste feito, o ajuste continua.
- No modo de desenvolvimento e no modo dividido, o programa já roda na conta do dono e chama direto.

### O que muda na página

- Com o ajuste feito, a página passa ao "tamanho real" (o que o dono prefere) e o menu ⋯ mostra "Escala do notebook: ligada (150%)". O dono continua podendo escolher outro tamanho.
- **Botão de ligar e desligar** (decisão do dono: ele quer poder controlar, caso a tela do desktop como está fique melhor numa situação): "Escala do notebook: ligada/desligada" no menu ⋯. Desligar volta a escala na hora; religar aplica. **A escolha é lembrada no navegador de cada aparelho** (desligou no notebook, fica desligado no notebook até religar; o computador da empresa não é afetado). Com o botão desligado, a página não pede ajuste ao conectar. No celular o item não aparece.
- **"Encerrar sessão"** (decisão do dono), item novo no menu ⋯, em qualquer aparelho: fecha a conexão de verdade, a sessão deixa de valer (a próxima entrada pede a senha do RemDesk, e a página esquece o código guardado na aba) e a escala volta na hora. É o jeito de devolver o desktop sem esperar os 5 minutos, por exemplo antes de sentar nele em casa. Registrado como um evento a mais no registro de acessos.
- Se o ajuste falhar (interface recusada, conta diferente), a página mostra uma linha discreta: "Não foi possível ajustar a escala do desktop." e segue como hoje.

### O que não muda

- Resolução física, captura, vídeo, mouse e teclado: a captura já é em pontos físicos e o programa já é ciente da escala de cada monitor (os desenhos do ponteiro passam a vir maiores, o que é o certo).

### Registro

Só "escala: 150% aplicada (monitores 1 e 2)", "escala: devolvida", "escala: recusada (código N)". Nunca conteúdo.

## Efeitos que o dono precisa saber

- **As janelas abertas no desktop mudam de tamanho e de lugar** na troca e na volta; o Windows nem sempre devolve cada janela ao lugar exato.
- **Programas antigos** (sem ciência de escala) ficam borrados até serem reabertos.
- **Os monitores de casa** mostram tudo em 150% enquanto o dono usa de longe.
- A interface é não documentada: uma atualização do Windows pode quebrá-la. Nesse caso a página avisa e o RemDesk segue como hoje.

## Riscos a provar primeiro (primeiro passo do plano)

1. A troca feita por `remdesk display-scale` aberto pelo serviço com a conta do dono (serviço instalado).
2. A troca com a sessão bloqueada (para a volta depois de 5 minutos, quando o dono bloqueou antes de sair).
3. O valor fica gravado depois de reiniciar, e a volta ao entrar na conta funciona.

## Aceite (com o dono, no notebook)

1. Conectar pelo notebook: os dois monitores vão a 150%, a página fica em "tamanho real", a letra tem o tamanho da do notebook e cabe na largura sem rolar.
2. Chrome, terminal e Claude nítidos no desktop.
3. Fechar a página: depois de 5 minutos o desktop volta à escala de antes (o monitor 2 volta ao valor cru −4).
4. Queda curta (desligar o Wi-Fi do notebook por alguns segundos): a escala não muda.
5. Conectar pelo S25 com o notebook ajustado: a escala volta.
6. Menu ⋯: desligar volta na hora; religar aplica; conectar de novo depois de desligar não ajusta (lembrado no notebook).
6b. Menu ⋯ → "Encerrar sessão": a escala volta na hora e a próxima entrada pede a senha.
7. Reiniciar o desktop com o ajuste feito (simulando uma falha): ao entrar na conta, volta à escala de antes.

## Chamadas do agente (o dono pode mudar)

- Ajuste automático ao conectar pelo notebook (ou por qualquer computador com escala acima de 100%).
- O "desligada" do botão é lembrado no navegador de cada aparelho (o dono não escolheu entre isso, "só esta conexão" e "lembrado no desktop"; esta foi a recomendação do agente).
- O "computador da empresa" segue a mesma regra (escala do aparelho que controla).
- Celular nunca ajusta (detectado pelo toque).
- Degrau alvo: o maior que não passa da escala do aparelho; nunca abaixo da escala de antes; troca de aparelho vai direto à nova escala.
- A volta acontece também com o desktop bloqueado; se o Windows recusar, tenta de novo até dar certo.
- Se o dono mudar a escala à mão durante o ajuste, a volta respeita a escolha dele.
- A página passa sozinha ao "tamanho real" quando o ajuste é feito.
- A volta grava o valor relativo cru, não a porcentagem.
- O arquivo do "antes" nunca é regravado enquanto existe.

## Emenda de 2026-12-12, no aceite: só os monitores tão largos quanto a tela de quem controla

No primeiro uso pelo notebook, o monitor 1 (2560×1440) ficou bom em 150%, mas o monitor 2 (1920×1200) ficou estranho: em 150% ele passa a valer como uma tela de 1280×800, e antes já cabia inteiro no notebook. **Decisão do dono ("Só resolução ≥ notebook"):** a página manda também a largura da própria tela em pixels físicos (`w` = `screen.width × devicePixelRatio`), e o desktop só ajusta os monitores pelo menos tão largos quanto ela; os mais estreitos ficam (ou voltam) como estavam. Substitui a decisão "(a) ajustar os dois monitores ao conectar".

Chamadas do agente: compara só a largura (pela altura, o monitor 1, com 1440, ficaria abaixo dos 1600 do notebook); folga de 5% para o arredondamento da página (1707 × 1,5 = 2560,5); sem largura (`w` ausente ou 0), vale a regra antiga (todos). Efeito: vista no notebook, a letra do monitor 2 continua menor; o "Ampliar 150%" do menu serve para ele.

**Correção do entendimento (mesmo dia):** o que o dono estranhou no monitor 2 era a página ter passado ao "Tamanho real" para todos os monitores; o monitor 2, mais estreito, deixou de preencher a tela do notebook e ficou pequeno no meio. Agora o "Tamanho real" automático vale só para o monitor que o desktop ajustou (tão largo quanto a tela de quem controla) e só enquanto a escala está aplicada; os outros seguem o tamanho que o dono escolheu. Nada disso é gravado no aparelho; um tamanho escolhido à mão vale até o fim da sessão.
