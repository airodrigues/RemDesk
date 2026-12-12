# RemDesk: mover janela para o outro monitor — design curto

Data: 2026-12-12. Situação: **aprovado pelo dono em 2026-12-12** ("aprovo assim, pode fazer").

- **Para que serve:** mover a janela ativa do desktop entre os monitores quando o atalho Win+Shift+seta não chega ao desktop (fora da tela cheia, no S25, em qualquer navegador).
- **Como:** item "Mover janela para o outro monitor" no menu ⋯. Manda ao desktop o atalho do Windows Win+Shift+→ (com dois monitores, alterna entre eles) e em seguida a página passa a mostrar o monitor seguinte (chamada do agente, aprovada: senão a janela some da vista).
- **Quando aparece:** só com mais de um monitor. Nas telas de senha não faz nada.
- **Abordagens descartadas:** mover pela API do Windows (mais código, mesmo efeito); dois itens, um por direção (com dois monitores basta um).
- **Fora:** nada no servidor nem no ajudante muda.
- **Aceite:** pelo notebook fora da tela cheia e pelo S25, a janela ativa vai para o outro monitor e a página mostra esse monitor; o teste dos textos da página passa.
