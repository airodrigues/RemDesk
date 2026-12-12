# RemDesk: passar arquivos entre o aparelho que controla e o desktop — design

Data: 2026-12-12. Situação: **aprovado pelo dono em 2026-12-12** ("Aprovo"), com a emenda da seção 12 (também aprovada), depois do leitor independente. A aprovação não autoriza instalar nada: reinstalar o serviço é pedido na hora.

Complementa o design da fase 2 (`2026-12-10-remdesk-fase2-controle-remoto-design.md`) e o do copiar e colar texto (`2026-12-12-remdesk-area-de-transferencia-design.md`), cujas regras de segurança continuam valendo aqui.

## 1. Por que

O dono pesquisa e prepara coisas no notebook (o computador que ele tem à mão) e deixa o trabalho pesado rodando no desktop, que tem muito mais poder de processamento. Hoje, para levar um arquivo do notebook ao desktop, ele salva no Google Drive, espera subir, entra no desktop, navega até o arquivo e baixa. Ele quer que o RemDesk faça essa ponte direto, como as ferramentas de mercado fazem: "é mais prático, mais direto".

Exemplos dele: uma planilha Excel ou um CSV para importar, um VBScript para automação no SAP, a imagem de um layout de tela encontrada numa pesquisa e que ele quer entregar ao Claude do desktop.

## 2. Objetivos

- **Notebook → desktop (o uso principal):** arrastar um ou mais arquivos para a página do RemDesk, ou escolher pelo item "Enviar arquivo ao desktop" do menu ⋯. Eles chegam numa pasta fixa do desktop e ficam na área de transferência do desktop, prontos para um Ctrl+V.
- **Desktop → notebook (uso menor):** no Explorer do desktop, o dono seleciona o arquivo e dá Ctrl+C. A página mostra uma faixa com o nome e o tamanho e o botão "Baixar". Um clique e o arquivo vai para os Downloads do aparelho.
- **O S25 vem junto:** a mesma página. Lá não existe arrastar, então envia pelo item do menu (o Chrome do Android abre o seletor de arquivos do celular). Para receber, é a mesma faixa com "Baixar", e o Chrome salva em Downloads.
- **Tamanho:** arquivos pequenos no dia a dia; de vez em quando 20 a 30 MB. Limite de **100 MB por arquivo**.
- **Enquanto o arquivo passa, a tela não trava e o mouse e o teclado continuam respondendo.** A transferência pode ir mais devagar; o controle não.

## 3. Fora do escopo (não-objetivos)

- **Pastas.** Copiar uma pasta no desktop mostra na faixa "Pastas não passam: compacte em .zip antes."; arrastar uma pasta para a página mostra o mesmo aviso.
- **Navegar pelas pastas do desktop dentro da página.** Descartado na conversa (opção 3): dá mais trabalho e põe as pastas à vista.
- **Retomar uma transferência interrompida.** Se a conexão cair no meio, a transferência se perde e é preciso mandar de novo.
- **Colar um arquivo copiado no notebook direto na página (Ctrl+V de arquivo).** Fica como ideia para depois; o arrastar e o menu cobrem o uso.
- **Arquivos "virtuais"** (anexo do Outlook arrastado, item dentro de um .zip aberto no Explorer): não passam; só arquivos de verdade no disco.
- **Outros usuários** (a família do dono): é futuro incerto. Continua valendo um login do Tailscale por desktop, o do dono.

## 4. O que não pode acontecer (anti-objetivos)

- **O RemDesk ler ou gravar um arquivo com mais direitos que a conta do Windows que está na tela.** O serviço roda com a conta do sistema; se ele lesse o caminho que estiver na área de transferência com esses direitos, qualquer programa da sessão poderia usar o RemDesk para tirar do desktop um arquivo que o dono nem consegue abrir. Toda leitura e toda gravação de arquivo é feita **com a conta do dono que está na tela** (seção 6.2).
- **Apagar ou sobrescrever um arquivo que já existe no desktop.** Nome repetido vira `nome (2).ext`.
- **A tela congelar ou o mouse atrasar enquanto um arquivo passa.**
- **Um arquivo passar sozinho.** Do desktop para o aparelho, só com o clique em "Baixar"; do aparelho para o desktop, só com o arrastar ou a escolha no menu.
- **Arquivo pela metade com o nome final.** Enquanto chega, ele tem outro nome; só ganha o nome certo quando está completo, e é apagado se a transferência falhar.
- **A página sair da tela do desktop porque o arquivo foi solto fora da área certa** (por padrão, o navegador abre o arquivo solto e sai da página).

## 5. Abordagens consideradas

### 5.1 Como o dono escolhe o arquivo do desktop (decidido pelo dono)

1. **Ctrl+C no Explorer do desktop, faixa "Baixar" na página.** Escolhida pelo dono. É o gesto que ele já faz e aproveita o vigia da área de transferência do copiar e colar texto.
2. Uma pasta de saída fixa, cujo conteúdo aparece numa lista na página. Mais simples de entender, mas pede um passo a mais (mover o arquivo para lá).
3. Navegar pelas pastas do desktop dentro da página. Descartada: mais trabalho e mais exposição.

### 5.2 Por onde os bytes passam (escolha do agente)

1. **Pela conexão de trabalho (WebSocket), em pedaços, passando pelo ajudante.** Descartada. Os pedaços dividiriam a fila com o mouse e o teclado (atraso no controle) e com o vídeo (a regra de "só manda o próximo quando o anterior saiu" já confundiu envio lento com rede lenta uma vez). O canal com o ajudante tem limite de 24 MB por mensagem, e a página teria de montar até 100 MB na memória do celular.
2. **Por pedidos HTTP próprios ao serviço, numa conexão separada (escolhida).** O envio é um `POST` com o arquivo no corpo, lido aos pedaços pelo serviço e gravado direto no disco; o navegador mostra o progresso sozinho. O recebimento é um `GET` que o navegador trata como download comum (vai para os Downloads, sem a página guardar o arquivo na memória). O ajudante só avisa "há um arquivo copiado" e põe o arquivo recebido na área de transferência. A conexão de trabalho continua só com tela, mouse e teclado.

Custo da 2: duas rotas novas no servidor, com a mesma conferência de identidade, `Host` e `Origin` das outras, e uma autorização própria para o download (seção 6.4).

## 6. Como funciona

### 6.1 Notebook → desktop

1. O dono arrasta arquivos para qualquer ponto da página, ou escolhe no menu ⋯ → "Enviar arquivo ao desktop" (seletor com vários arquivos).
2. A página confere o tamanho de cada um. Acima de 100 MB: "planilha.xlsx tem 140 MB; o limite é 100 MB." e esse não vai.
3. Os arquivos vão um de cada vez, cada um num `POST /api/files` com o código da sessão num cabeçalho e o nome do arquivo noutro (codificado), sem nada na URL. A página mostra "Enviando planilha.xlsx: 40%" com o botão "Cancelar".
4. O serviço grava em `Downloads\RemDesk\` do dono (a pasta Downloads de verdade dele, que pode estar no OneDrive), com um nome provisório (`planilha.xlsx.remdesk-parte`), e renomeia no fim, sem sobrescrever (`planilha (2).xlsx`).
5. Quando o último arquivo do lote termina, o ajudante põe **todos os arquivos do lote** na área de transferência do desktop, como se o dono tivesse dado Ctrl+C neles no Explorer. A página mostra "planilha.xlsx chegou em Downloads\RemDesk. Já está copiado: Ctrl+V cola no desktop."
6. Se der erro (disco cheio, conexão caiu, Cancelar), o arquivo provisório é apagado e a página diz o que houve.
7. **Os arquivos que chegaram passam a ser a cópia mais nova.** Pela regra do copiar e colar texto, a página manda o texto do notebook ao desktop quando volta ao foco e antes de cada Ctrl+V, e isso substituiria os arquivos na área de transferência do desktop. Quando um lote chega, a página passa a tratar o texto que estiver copiado no notebook naquele momento como já mandado; só um texto novo copiado no notebook volta a valer. Assim o Ctrl+V seguinte cola os arquivos.
8. **Imagem PNG sozinha também vai como imagem.** Se o lote for um único arquivo `.png`, além da lista de arquivos o ajudante põe o conteúdo dele na área de transferência no formato de imagem PNG, que é o que muitos programas (o Claude do desktop, provavelmente) aceitam ao colar. Outros formatos de imagem (JPG) vão só como arquivo.

### 6.2 Com que conta o arquivo é lido e gravado

- No serviço, a leitura e a gravação de arquivos é feita **se passando pela conta do dono que está na tela** (o serviço tem o poder de pegar o token dessa sessão; o ajudante, sem os poderes especiais, não tem). A pasta Downloads é a dessa conta, achada com o token dela.
- No programa comum (etapa 1 e modo de desenvolvimento), o programa já roda com a conta do dono; não há troca.
- **Ninguém na conta do Windows (tela de login), sessão bloqueada, ou janela de permissão à vista:** nada passa, nas duas direções. A página diz "Entre na conta do Windows para passar arquivos." ou "Desbloqueie o desktop para passar arquivos.".
- Antes de gravar, o serviço confere que `Downloads\RemDesk` é uma pasta de verdade (não um atalho de pasta que aponte para outro lugar); se não for, recusa com aviso.

### 6.2.1 O que muda no meio de uma transferência

- **Outro aparelho assume a sessão:** a transferência em curso da sessão antiga é interrompida; um envio pela metade é apagado.
- **O desktop bloqueia ou aparece uma janela de permissão no meio de um envio:** o arquivo termina de ser gravado na pasta, mas não vai para a área de transferência; a página diz "planilha.xlsx chegou em Downloads\RemDesk (o desktop está bloqueado: não ficou copiado)."
- **Um download já autorizado** termina mesmo se o desktop bloquear: o dono pediu antes.
- **A conexão de trabalho cai:** o envio pela metade é apagado; um download em curso segue até o fim, pela autorização que já tinha.

### 6.3 Desktop → notebook

1. O vigia da área de transferência do ajudante (o mesmo do texto, a cada 250 ms) passa a ver também arquivos copiados no Explorer.
2. Quando aparece uma cópia nova de arquivos, o ajudante manda ao serviço a lista de caminhos. O serviço confere cada um com a conta do dono (existe, é arquivo, tamanho) e manda à página uma oferta: nome e tamanho de cada arquivo.
3. A página mostra uma faixa: "planilha.xlsx (2 MB) copiado no desktop" com "Baixar" e "×". Vários arquivos: "3 arquivos copiados no desktop (12 MB)" e "Baixar" baixa um de cada vez (o navegador pode perguntar uma vez se a página pode baixar vários arquivos). Pasta na seleção: a faixa avisa que pastas não passam e oferece só os arquivos. Acima de 100 MB: a faixa avisa e não oferece aquele.
4. "Baixar" pede ao serviço, pela conexão de trabalho, uma autorização de uso único para aquele arquivo; com ela a página abre o download (`GET /api/files/<autorização>`), que o navegador salva nos Downloads do aparelho com o nome original.
5. A faixa some com "×", quando outra coisa é copiada no desktop, ou depois do download.

Regras herdadas do texto: ao conectar, o que já estava copiado no desktop **não** é oferecido; nas telas de senha nada é lido.

### 6.4 Autorização do download

- A autorização é um valor aleatório que vale **uma vez só**, por **60 segundos**, só para aquele arquivo e só para a sessão que pediu. Ela vai na URL do `GET` (o navegador precisa de uma URL para baixar), por isso o código da sessão nunca vai na URL.
- O `GET` passa pela mesma conferência de quem é o aparelho (Tailscale) e do `Host` que todas as rotas.
- Abrir o download não pode derrubar a conexão de trabalho nem tirar a página da tela cheia (a conferir na construção; se tirar da tela cheia, anotar).

### 6.5 Sem eco

Quando o ajudante põe na área de transferência os arquivos que acabaram de chegar (6.1, passo 5), o vigia não pode oferecê-los de volta à página. Vale a mesma memória que impede o eco do texto, estendida a arquivos.

### 6.6 Nomes

O nome que vem da página é limpo antes de virar arquivo: tira qualquer pedaço de caminho (`\`, `/`), `:` e os caracteres que o Windows não aceita, pontos e espaços no fim, e nomes reservados do Windows (`CON`, `NUL`, `COM1`…, que ganham um `_` na frente). Nome vazio depois de limpar vira `arquivo`. Nome muito comprido é encurtado mantendo a extensão.

### 6.7 Registro

O registro do serviço anota cada transferência com a direção, o tamanho e o resultado, **sem o nome do arquivo** (a mesma regra do texto: o que passou não vai para o registro).

## 7. Restrições

- Código escrito do zero; RustDesk só como referência.
- Toda dependência nova é conferida com `cargo tree` (nada GPL nem AGPL); a ideia é não precisar de nenhuma (o corpo do `POST` é o arquivo puro, sem formulário).
- O serviço continua escutando só no endereço do Tailscale; as rotas novas recusam como as outras (identidade, `Host`, `Origin` no `POST`).
- Imagens e arquivos do dono não entram no repositório; os testes usam arquivos inventados.
- Instalar o serviço com a versão nova é ponto de autorização do dono.

## 8. Riscos a provar primeiro

1. **Ctrl+V do arquivo recebido** (6.1, passos 5 e 8): pôr arquivos (e a imagem PNG) na área de transferência a partir do ajudante (conta do sistema na sessão do dono) e colar no Explorer e no Claude do desktop. Só se prova com o serviço instalado. **Se não funcionar,** o arquivo fica na pasta e a página diz onde ("chegou em Downloads\RemDesk"), sem a promessa do Ctrl+V.
2. **Se passar pela conta do dono a partir do serviço** para achar a pasta Downloads dele e ler e gravar com os direitos dele.
3. **O download pelo navegador sem derrubar nada** (6.4), no Chrome do notebook e no do S25.

## 9. Aceite (com o dono, pelo notebook e pelo S25)

1. Arrastar uma planilha de alguns KB para a página: chega em `Downloads\RemDesk` do desktop, igual ao original.
2. Ctrl+V no Explorer do desktop cola o arquivo; Ctrl+V no Claude do desktop anexa uma imagem PNG de teste. Com um texto copiado no notebook antes de arrastar, o Ctrl+V ainda cola o arquivo.
3. Um arquivo de cerca de 30 MB pelo menu ⋯, com o mouse mexendo durante o envio: a barra de progresso anda e o controle não trava.
4. Mandar duas vezes o mesmo nome: o segundo vira `nome (2).ext`.
5. Ctrl+C num arquivo no Explorer do desktop: a faixa aparece no notebook; "Baixar" salva nos Downloads do notebook, igual ao original.
6. Ctrl+C numa pasta: a faixa avisa que pastas não passam.
7. S25: enviar uma foto pelo menu e baixar um arquivo copiado no desktop.
8. Com o desktop bloqueado: a página não deixa passar e diz por quê.
9. Fechar a aba no meio de um envio: não sobra arquivo pela metade no desktop.

Pelos testes automáticos: limpeza de nomes, nome repetido, limite de 100 MB, autorização de uso único e vencida, recusa sem sessão, recusa do `POST` sem `Origin`, eco de arquivos.

## 10. O que fica para quem constrói

- O tamanho dos pedaços lidos e gravados, e como o envio dá a vez ao vídeo para a tela não travar.
- O formato exato das mensagens novas na conexão de trabalho e no canal com o ajudante (oferta de arquivos, pedido de autorização, aviso de arquivo recebido).
- Como o serviço consegue o token do dono e se passa por ele, e como o programa comum faz o mesmo sem troca.
- O visual da faixa e da barra de progresso, seguindo a página de hoje.

## 11. Chamadas do agente (o dono pode mudar)

- A transferência vai por HTTP próprio, fora da conexão de trabalho (5.2).
- A pasta de destino é `Downloads\RemDesk`.
- Vários arquivos de uma vez: sim, nas duas direções, um de cada vez.
- Limite de 100 MB por arquivo.
- O registro não anota o nome do arquivo.
- Arquivos recebidos não ganham a marca "veio da internet" do Windows (que faria o VBScript pedir confirmação ao abrir).
- A faixa do desktop → notebook nunca baixa sozinha.
- Arquivos que chegam passam na frente do texto copiado no notebook (6.1, passo 7). Muda um pouco a regra "o notebook ganha" do copiar e colar texto, só nesse caso.
- Uma imagem PNG sozinha vai também como imagem (6.1, passo 8).
- O que acontece no meio de uma transferência quando a sessão muda, o desktop bloqueia ou a conexão cai (6.2.1).

## 12. Emenda de 2026-12-12 (aprovada pelo dono: "Leitor na minha conta")

**O que o aceite mostrou:** o ajudante, com a conta do sistema, não enxerga listas de arquivos na área de transferência (nem a do Explorer nem a de um programa comum): depois de um Ctrl+C no Explorer ele viu "1 formato(s); arquivos: não; texto: não", enquanto na conta do dono a mesma cópia mostra a lista. O texto continua passando, e pôr arquivos na área de transferência (envio) funciona. O passo 1 da seção 6.3 não vale como estava.

**Como fica o desktop → notebook (serviço):**
1. O vigia do ajudante continua olhando a sequência da área de transferência. Quando ela muda e ele não consegue ler nada (nem texto nem arquivos), ele avisa o serviço ("mudou e não li").
2. O serviço abre por um instante um **leitor** (`remdesk clip-reader`, o mesmo programa de `C:\Program Files\RemDesk`), **com a conta do dono** (token da sessão à vista), na área de trabalho `winsta0\default`. O leitor lê a lista de arquivos copiados, escreve os caminhos para o serviço por um cano anônimo herdado e fecha. O serviço espera no máximo 3 s e aceita no máximo 1 MB de resposta.
3. Os caminhos continuam sendo dados de fora: o serviço confere cada um com a conta do dono (como já fazia) antes de oferecer.
4. **Sem eco:** a memória dos arquivos que vieram da página passa a ficar no serviço (o ajudante nunca vê as listas); a lista lida que for igual à última que veio da página não volta, uma vez.
5. Continuam valendo: nada nas telas de senha; o que já estava copiado ao conectar não é oferecido.
6. No programa comum (que já é o dono) não há leitor: a lista é lida direto.

**Sem limite de tamanho** (pedido do dono): os arquivos passam em pedaços direto para o disco nas duas direções, então o limite de 100 MB sai, junto com os avisos dele. Continua só o limite de 20 MB para uma imagem PNG ir também como imagem (acima disso, só como arquivo).

**Primeira prova na próxima instalação:** o leitor aberto pelo serviço enxerga a área de transferência do dono.

## 13. Decisão de 2026-12-12: arquivo com o desktop bloqueado (dono: "Pode passar")

No aceite, logo depois do "Bloquear", o Windows mostra a "cortina" do relógio na área de trabalho comum, e um arquivo mandado nessa hora chegou em `Downloads\RemDesk` e ficou copiado. O dono decidiu que isso pode continuar: o arquivo é dele, é gravado com a conta dele e fica pronto para colar ao desbloquear. Continua valendo que, com o campo do PIN, a tela de login ou a janela de permissão à vista, nada passa (o RemDesk só sabe que está "bloqueado" por essas telas).
