# Sprint atual

Atualizado em 2026-12-15. Ramo `fase2-controle`; o `main` está igual a ele desde 2026-12-13 (`336aeab`).

## Em andamento

Nada. A janela de estatísticas foi concluída e aceita em 2026-12-15 (`docs/fase2-extras.md`). Falta perguntar ao dono se avança o `main` (`git fetch . fase2-controle:main`, só com o ok dele).

## Ocorrências de 2026-12-15 (fora do código)

- **Tailscale do S22 caiu em 2026-12-13 às 17:30** (o dono viu uma mensagem de erro no aparelho; texto não registrado) e ficou fora até 2026-12-15 à tarde, quando o dono religou. O aparelho e o agente seguiram de pé (ping e porta 8765 responderam pela rede de casa). Nesse intervalo não dava para acordar o desktop de fora. Pedido ao dono: no S22, "VPN sempre ativa" do Tailscale ligada e bateria do Tailscale "Sem restrições" (não confirmado). Pesa no aceite 6 da fase 1. O S25 também aparecia fora desde 2026-12-13 20:37.
- **Tailscale do desktop amanheceu desligado** ("Tailscale is stopped"; o serviço dele estava rodando, em início automático e com `ForceDaemon`). Causa não achada (os registros do cliente estavam vazios). O dono religou; o instalador do RemDesk tinha recusado por isso, sem mudar nada.
- **O desktop foi desligado pelo menu Iniciar** em 2026-12-14 00:39 e 2026-12-15 02:25 (conta do dono; ele acha que pode ter sido engano). Desligamento normal não conta como queda no aceite 18.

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
