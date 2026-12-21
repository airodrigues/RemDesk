# Sprint atual

Atualizado em 2026-12-19. Ramo `fase2-controle`; o `main` está igual a ele desde 2026-12-15.

## Em andamento

Nada. A janela de estatísticas foi concluída e aceita em 2026-12-15 (`docs/fase2-extras.md`), e o `main` avançou até ela com o ok do dono.

## Ocorrência de 2026-12-19 (S22)

- **O S22 ficou sem Wi-Fi de 2026-12-15 22:42 a 2026-12-19 08:45, depois de uma falta de energia.** O roteador caiu e voltou, mas o S22, de tela apagada, não reconectou; voltou dois segundos depois de o dono acender a tela pelo botão lateral. Não houve reinício nem atualização. O app do RemDesk nunca caiu (mesmo processo desde 2026-12-10). O pareamento do `adb` tinha sumido do S22 (causa não explicada) e foi refeito com o código do dono. Detalhes: `docs/fase1-agente-s22.md`, aceite 6; regra: erro 13 de `docs/ERROS_E_CORRECOES.md`. **Corrigido em 2026-12-19:** o app `0.1.1` do S22 acende a tela quando o Wi-Fi some por 3 min (com a tela apagada, a busca de rede fica com o chip, que não achou o roteador). Instalado e testado com os roteadores fora da tomada: passou. Detalhes em `docs/fase1-agente-s22.md`, aceite 6. O dono viaja em 2026-12-20 por um mês: o S22 fica sozinho com a `0.1.1`. Os commits estão no ramo `fase2-controle`, sem push; o `main` não foi avançado. **O dono decidiu viajar sem testar o R6** (desktop ligar pela rede depois de ficar sem energia): se faltar energia durante a viagem, o desktop pode não ligar pelo "Ligar" da página. Testar na volta.

## Ocorrências de 2026-12-15 (fora do código)

- **Tailscale do S22 caiu em 2026-12-13 às 17:29:57 por atualização automática da Play Store** (lido pelo `adb` em 2026-12-15: `dumpsys activity exit-info com.tailscale.ipn` → `reason=16 (PACKAGE UPDATED)`, `lastUpdateTime=2026-12-13 17:29:57`, versão 1.106.5). A "VPN sempre ativa" estava ligada (`always_on_vpn_app=com.tailscale.ipn`, sem bloqueio), mas não religou depois da atualização: o Android mostrou o aviso "VPN sempre ativa desconectada" (`AlwaysOnDisconnectedDialog`), que o dono tocou em 2026-12-15 15:43 para religar. O aparelho não reiniciou (5 dias ligado) e o agente seguiu de pé. Nesse intervalo não dava para acordar o desktop de fora. Pesa no aceite 6 da fase 1. O S25 também ficou fora desde 2026-12-13 20:37 (provavelmente a mesma atualização; não conferido). **Feito pelo dono em 2026-12-15 no S22:** desligou a atualização automática do Tailscale e de todos os apps da Play Store, o download automático da atualização do sistema e o reinício automático da Samsung (a Galaxy Store ficou como está: sem conta entrada). Atualizar à mão, com o dono por perto, e conferir o Tailscale "Connected" depois. **Ideia para depois de 2026-12-17:** o agente do S22 religar o Tailscale sozinho quando ele cair (pede design).
- **Tailscale do desktop desligado de 2026-12-13 22:01 a 2026-12-15 15:34** (registro dele: `EditPrefs: MaskedPrefs{WantRunning=false}`, o mesmo que clicar em "Disconnect"; quem pediu não aparece; nenhuma sessão do Claude rodou `tailscale down`). O serviço dele está em início automático e com `ForceDaemon`, e a atualização automática dele está ligada (atualizou para 1.106.5 em 12/12 22:55 e 1.106.6 em 14/12 23:32, sem desligar). O RemDesk ficou "esperando o Tailscale conectar…" e entrou no ar sozinho quando o dono religou. **Aceite 18 passou** quanto ao serviço (ver `docs/fase2-etapas.md`).
- **Proteção posta em 2026-12-15 (dono: "a"):** regra de administrador do Tailscale `HKLM\SOFTWARE\Policies\Tailscale\ReconnectAfter` = `5m` (REG_SZ); `tailscale syspolicy list` a mostrou sem erro (plano gratuito). Testado: `tailscale down` às 16:10:47, reconectou sozinho às 16:15:49; o RemDesk seguiu escutando no `100.111.150.85:443` sem reiniciar e o dono entrou pelo notebook depois (o risco "escuta não refeita depois de `tailscale down/up`" não se confirmou). Para tirar: apagar o valor e rodar `tailscale syspolicy reload` como administrador.
- **O desktop foi desligado pelo menu Iniciar** em 2026-12-14 00:39 e 2026-12-15 02:25 (conta do dono; ele acha que pode ter sido engano). Desligamento normal não conta como queda no aceite 18.

## Pendências com data

- **Fase 1, aceite 6 (sete dias do S22 na tomada, de 2026-12-10 13:33 a 2026-12-17 13:35): lido em 2026-12-19.** Pela regra escrita, passou (mesmo processo, nenhum reinício); ressalva: o S22 ficou sem rede cerca de 85 das 168 h (Tailscale de 13 a 15/12; Wi-Fi depois da falta de energia de 15/12). A decisão é do dono. Detalhes: `docs/fase1-agente-s22.md`, seção final.
- **Fase 2, etapa 3 (S22: link "Conectar" e correção do filtro de acesso): só depois de 2026-12-17 13:35 e do aceite 6.** Começa pelo teste do ataque (seção 8.7 do design da fase 2).

## Pendências sem data

- Fase 2, aceite 19: desinstalar (`remdesk uninstall`, elevado).
- **Relato do dono em 2026-12-21, já em viagem:** o RemDesk funcionou "perfeitamente", primeiro na estrada, só com o celular no 5G, e depois numa internet de banda larga fora de casa.
- **R6 falhou em 2026-12-20:** depois de tirar o desktop da tomada, o "Ligar" não o acordou. Corrigido no mesmo dia: o dono ajustou a BIOS ("Restore AC Power Loss" = "Power On") e o desktop passou a ligar sozinho quando a energia volta, testado (detalhes em `docs/fase1-agente-s22.md`, "Pendências do dono", item 4).
- Fase 1, testes que só o dono faz: aceites 2 e 5 (roteiro em `docs/fase1-agente-s22.md`, "Pendências do dono"). O aceite 1 passou em 2026-12-11.
- Achados menores adiados: fase 1 (lista na Tarefa 10 de `docs/fase1-agente-s22.md`), escala (`docs/fase2-extras.md`). Corrigir só se o dono pedir.
- Não conferidos pelo dono: a quebra de linha do teclado do celular indo como Enter; a roda com dois dedos no celular; o monitor 2 no G5 (opcional).
