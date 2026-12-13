# Sprint atual

Atualizado em 2026-12-13. Ramo `fase2-controle`, à frente do `main` (`b727caf`); ver `git log main..fase2-controle`.

## Em andamento: escala do notebook (fechamento)

- **Feito:** tarefas 1 a 6, revisão final, emenda do aceite e aceites 1 a 5 (o 5, reinício com a escala aplicada, passou em 2026-12-13). Detalhes: `docs/fase2-extras.md`, seção "Escala do notebook".
- **Falta:** perguntar ao dono se avança o `main` (`git fetch . fase2-controle:main`, só com o ok dele).

## Pendências com data

- **Fase 2, aceite 18 (três dias de uso normal): conferir a partir de 2026-12-14 à noite.** Como: `docs/fase2-etapas.md`, Tarefa 17 (eventos 7031/7034/7036 do serviço `RemDesk`).
- **Fase 1, aceite 6 (sete dias do S22 na tomada): a partir de 2026-12-17, 13:35.** Números do começo e o que ler, na ordem: `docs/fase1-agente-s22.md`, seção final. Até lá não reinstalar o app, não reiniciar nem atualizar o S22.
- **Fase 2, etapa 3 (S22: link "Conectar" e correção do filtro de acesso): só depois de 2026-12-17 13:35 e do aceite 6.** Começa pelo teste do ataque (seção 8.7 do design da fase 2).

## Pendências sem data

- Fase 2, aceite 19: desinstalar (`remdesk uninstall`, elevado).
- Fase 1, testes que só o dono faz: aceites 2 e 5 e o risco R6 (roteiro em `docs/fase1-agente-s22.md`, "Pendências do dono"). O aceite 1 passou em 2026-12-11.
- Risco não testado: `tailscale down`/`up` com o serviço rodando (a escuta presa ao `100.x:443` pode não ser refeita). Pede autorização.
- Achados menores adiados: fase 1 (lista na Tarefa 10 de `docs/fase1-agente-s22.md`), escala (`docs/fase2-extras.md`). Corrigir só se o dono pedir.
- Não conferidos pelo dono: a quebra de linha do teclado do celular indo como Enter; a roda com dois dedos no celular; o monitor 2 no G5 (opcional).
