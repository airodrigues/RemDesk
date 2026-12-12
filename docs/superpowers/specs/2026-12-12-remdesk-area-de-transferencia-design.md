# RemDesk: copiar e colar texto (área de transferência) — design

Data: 2026-12-12. Situação: **aprovado pelo dono em 2026-12-12** ("Aprovo"), inclusive as chamadas do agente listadas abaixo.
Tamanho: mudança pequena (design curto, sem verificação por leitor independente).

## Para que serve

O dono usa o RemDesk do notebook (e às vezes do S25) para trabalhar no desktop, principalmente com o Claude. A maior dor dele nas ferramentas de mercado é não conseguir levar textos de um lado para o outro ("perco muuuito por não conseguir transferir as memórias"). Ele quer **as duas mãos**: o que copia no aparelho que controla cola no desktop, e o que copia no desktop cola no aparelho.

## Metas

- Texto copiado no notebook cola no desktop com o Ctrl+V de sempre, sem clicar em nada.
- Texto copiado no desktop já está na área de transferência do notebook quando o dono sai da página e cola em outro programa.
- No S25, as duas direções por botão, no menu ⋯.
- Textos longos passam (até 1 MB de cada vez).

## Fora (decidido pelo dono)

- Imagens, arquivos e texto formatado (HTML, RTF): ficam para a funcionalidade de arquivos, mais adiante. Só texto simples agora.

## O que seria fracasso, mesmo funcionando

- O texto ficar ricocheteando entre os dois lados ("eco") ou trocar sozinho o que o dono acabou de copiar.
- Conectar à página apagar o que o dono tinha copiado no notebook antes de abrir a página.
- O Ctrl+V colar o texto **antigo** do desktop em vez do que acabou de ser copiado no notebook.
- Quebrar o teclado, o mouse ou o vídeo que já funcionam.

## Decisões do dono

- **Duas mãos, sem trava de conteúdo.** Senha passa como qualquer texto; o dono aceita o risco ("para meu uso pessoal eu não quero essa limitação").
- **Só texto** agora; imagens vêm com os arquivos.
- **Jeito de construir: o automático pela conexão que já existe** (abordagem 1, abaixo), com botões no S25.

## Abordagens consideradas

1. **Automático pela conexão de trabalho que já existe (escolhida pelo dono).** O ajudante vigia a área de transferência do desktop e manda as mudanças; a página lê a do notebook quando o dono volta a ela e antes do Ctrl+V. Ganho: funciona como o dono está acostumado. Custo: evitar o eco e aceitar mensagens grandes.
2. **Só botões nos dois aparelhos.** Mais simples, sem pedir permissão ao navegador; mas dois cliques por cópia, que é justamente a dor do dono.
3. **Digitar o texto no desktop em vez de colar.** Já existe (mensagem de texto); descartada porque texto longo é lento, alguns programas embaralham e não resolve a volta (desktop → notebook).

## Como funciona

### Desktop → aparelho

- O ajudante olha o número de sequência da área de transferência do Windows (`GetClipboardSequenceNumber`) no mesmo ritmo em que já olha o ambiente à vista (250 ms). Quando muda e há texto (`CF_UNICODETEXT`), manda o texto à página pelo serviço.
- **Ao conectar, nada é mandado**: só as mudanças que acontecerem com a conexão aberta. (Assim abrir a página não apaga o que o dono copiou no notebook.)
- Não manda de volta um texto que ele mesmo acabou de pôr vindo da página (sem eco).
- A página põe o texto na área de transferência do notebook (`navigator.clipboard.writeText`). Se o navegador recusar porque a página não está em foco, guarda e tenta de novo quando ela voltar ao foco — mas ver a regra "quem ganha" abaixo.

### Aparelho → desktop

- A página lê a área de transferência do notebook (`navigator.clipboard.readText`) quando **volta ao foco** e **antes de mandar um Ctrl+V ou Shift+Insert**. Se o texto é diferente do último que passou por ela (em qualquer direção), manda ao desktop; o ajudante põe na área de transferência do Windows.
- O texto vai **antes** das teclas do Ctrl+V, pelo mesmo caminho e na mesma ordem, para o Ctrl+V colar o texto novo.
- **Quem ganha quando os dois mudaram enquanto o dono estava fora da página:** o do notebook (é o caso comum: o dono saiu para copiar algo). O texto do desktop guardado é descartado.
- O Chrome e o Edge pedem permissão para ler na primeira vez. Se o dono negar ou o navegador não deixar, a página avisa uma vez, numa linha, como liberar, e todo o resto continua funcionando.

### No celular (S25)

- Menu ⋯ → **"Colar no desktop"**: lê a área de transferência do celular (o toque é o que o Android exige), manda ao desktop e em seguida manda Ctrl+V.
- Menu ⋯ → **"Copiar do desktop"**: põe no celular o último texto que veio do desktop.
- A página também tenta o automático no celular; se o Android barrar, os botões resolvem.

### Telas de login, bloqueio e permissão

- Enquanto o ambiente à vista não é a área de trabalho normal, o ajudante não lê nem escreve a área de transferência; o que chegar da página nesse tempo é descartado. (Não há onde colar nessas telas, e o dono digita o PIN pelo teclado.)

### Limites e registro

- No máximo 1 MB de texto (em UTF-8) por vez, nas duas direções. Maior que isso não passa, e a página mostra uma linha dizendo o tamanho.
- O registro (`ajudante.log`, `remdesk.log`) anota só "texto de N bytes", **nunca o conteúdo**.

## Restrições

- Código escrito do zero, em Rust e na página que já existe; RustDesk só como referência.
- Nenhuma biblioteca nova, salvo funções do Windows pelo pacote `windows` que já é usado (se precisar de mais um recurso dele, conferir a licença com `cargo tree`, como sempre).
- Tem de funcionar com o serviço (ajudante com a conta do sistema, sem os poderes especiais) e com o programa comum.
- O caminho atual de teclas, mouse e vídeo não pode ficar mais lento.

## Chamadas do agente (o dono pode corrigir)

- **Ao conectar, não mandar o texto que já estava no desktop** (motivo acima).
- **O notebook ganha** quando os dois lados mudaram com o dono fora da página.
- **Quebras de linha:** o navegador usa `\n` e o Windows `\r\n`; o ajudante converte para `\r\n` ao pôr no desktop e a página usa o texto como vier ao pôr no notebook.
- **1 MB** de limite por vez.
- **"Colar no desktop" no celular já manda o Ctrl+V** em seguida (é o que se quer em quase todo caso).
- **Nada passa nas telas seguras.**

## O que fica para quem constrói

- O formato das mensagens novas (na página e no canal entre o serviço e o ajudante), respeitando que hoje uma mensagem de controle da página para em 16 KB e um texto pronto em 256 letras: o texto da área de transferência precisa de limite próprio (1 MB), sem afrouxar os outros.
- Como guardar o "último texto que passou" de cada lado para evitar o eco (testável sem Windows, no núcleo).
- O texto exato dos avisos da página.

## Como saber que deu certo (aceite)

1. Notebook → desktop: copiar uma frase com acentos, emoji e três linhas no notebook, voltar à página, Ctrl+V no Bloco de Notas e na caixa do Claude do desktop: sai igual, com as linhas certas.
2. Desktop → notebook: copiar no desktop, ir para outra janela do notebook, colar: sai igual.
3. Sem eco: depois de 1 e 2, a área de transferência de nenhum lado muda sozinha nos 10 s seguintes.
4. Abrir a página com algo copiado no notebook não apaga esse texto.
5. Um texto de cerca de 900 KB passa nas duas direções; um de 2 MB não passa e a página avisa.
6. S25: "Colar no desktop" e "Copiar do desktop" funcionam.
7. Com a tela bloqueada, colar no notebook não muda nada no desktop; depois de desbloquear, o caminho normal volta.
8. Teclas, mouse e vídeo continuam como antes (o atraso do diagnóstico não sobe).
9. Testes automáticos do núcleo (eco, limites, quebras de linha) e do servidor passam.
