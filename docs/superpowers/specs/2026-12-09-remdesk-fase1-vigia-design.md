# RemDesk — Fase 1: vigia que religa o agente

Data: 2026-12-09
Estado: aprovado pelo dono em 2026-12-09
Plano: `docs/superpowers/plans/2026-12-09-remdesk-fase1-vigia.md`

Complementa o design da fase 1 (`2026-12-08-remdesk-fase1-ligar-remotamente-design.md`). Trata do risco R5 daquele documento.

## 1. Intenção

O agente do S22 roda como um serviço do Android. Na Tarefa 8 foi medido que, **se o processo do app morre, o Android do S22 não religa o serviço**. O agente só volta quando o aparelho reinicia, quando o app é atualizado ou quando alguém toca em "Iniciar serviço".

A fase 1 não tem alerta: se o agente cair, o dono só descobre quando a página não abrir, e pode estar longe de casa por semanas. O objetivo 3 do design da fase 1 diz que o S22 funciona sozinho, sem ninguém tocar nele.

O **vigia** é uma peça pequena do app que confere, de minuto em minuto, se o agente está vivo, e o religa se não estiver.

## 2. Objetivos

1. Se o processo do app morrer, o agente volta sozinho. **Alvo: em até 2 minutos, com o S22 na tomada** (decisão do dono em 2026-12-09).
2. Se o núcleo não conseguiu iniciar (por exemplo, porta ocupada), o vigia tenta de novo a cada minuto.
3. O dono consegue ver, na tela do app, se o vigia está armado e quantas vezes ele já precisou agir. Sem isso, o teste de sete dias esconderia as quedas.
4. Um vigia que não consegue agir aparece como aviso; nunca falha em silêncio.

## 3. Fora do escopo

- **"Forçar parada" nas configurações do Android.** O Android cancela os alarmes do app; só reiniciar o aparelho ou abrir o app rearma. É limite da plataforma.
- **Agente travado mas com o processo vivo** (não responde, mas não morreu). O vigia não testa se a página responde.
- **Avisar o dono à distância.** A fase 1 continua sem alerta.
- Mudanças no núcleo em Rust ou na página. O vigia é só Kotlin. A página já mostra o "tempo no ar", que volta a zero depois de uma queda.

## 4. O que tornaria isso um fracasso

- O vigia derrubar ou reiniciar um agente que estava funcionando.
- O app travar a cada minuto quando o Android recusar o religamento.
- O vigia desarmar e ninguém perceber.

## 5. O que foi conferido

Na documentação do Android (lida em 2026-12-09):

- Um app em segundo plano só pode iniciar um serviço em primeiro plano em algumas situações. Uma delas: **o app estar fora da economia de bateria**.
- Um app fora da economia de bateria pode agendar alarmes exatos sem pedir outra permissão.
- Alarmes "folgados" têm a folga esticada para 10 minutos. O agendador de tarefas tem intervalo mínimo de 15 minutos.
- O alarme "de despertador" (`setAlarmClock`) pode iniciar serviço em primeiro plano a partir do segundo plano, mas exige a permissão `SCHEDULE_EXACT_ALARM` e mostra um ícone de alarme. Do Android 14 em diante essa permissão vem negada em apps recém-instalados: o dono teria de concedê-la à mão nas configurações ("Alarmes e lembretes").

Medido no S22 em 2026-12-09, só leitura (`dumpsys deviceidle`, `dumpsys alarm`):

- Na tomada e com a tela apagada, o aparelho **não** está em economia profunda (`mCharging=true`, `mState=ACTIVE`), embora a carga esteja limitada a 80%.
- Intervalo mínimo entre alarmes: 1 minuto. Cota de alarmes que tocam em economia profunda: 72 por hora em uma faixa e 7 por hora em outra. **Não se sabe ainda em qual faixa o alarme do RemDesk cai.**
- Só o Tailscale está fora da economia de bateria. O RemDesk ainda não está.

Medido na Tarefa 8: sem o processo, a trava do processador some e o S22 suspende com a tela apagada. Por isso o alarme precisa ser do tipo que acorda o aparelho.

## 6. Abordagens consideradas

| Abordagem | Tempo de volta | Por que sim ou não |
|---|---|---|
| **A. Alarme exato de 1 minuto, rearmado a cada toque** | cerca de 1 minuto | **Escolhida.** Cumpre o alvo, usa só a dispensa de bateria que a Tarefa 9 já pede |
| B. Alarme folgado | 10 minutos ou mais | Não cumpre o alvo |
| C. Agendador de tarefas do Android | 15 minutos ou mais | Não cumpre o alvo |
| D. Segundo processo vigiando o primeiro | segundos | Bem mais complexo; o Samsung costuma encerrar o app inteiro |
| E. Alarme "de despertador" | cerca de 1 minuto | **Reserva, não testada no S22.** Ícone de alarme na barra e uma permissão que o dono concede à mão; só com o aval do dono |

O dono escolheu o resultado (até 2 minutos). A técnica A é escolha do agente.

## 7. Como funciona

Uma peça nova, o `WatchdogReceiver`, é chamada pelo alarme. O Android guarda o alarme fora do app, então ele toca mesmo com o processo morto; nesse caso o Android cria um processo novo só para entregar o toque.

A cada toque, nesta ordem:

1. **Arma o próximo alarme** (60 s adiante). Vem primeiro para a corrente não quebrar se o resto falhar.
2. Se o serviço **não está vivo** neste processo: pede ao Android para iniciar o serviço, marcando o pedido como vindo do vigia. Se o Android recusar, soma uma recusa, guarda o motivo e não trava.
3. Se o serviço está vivo mas o **núcleo está parado por erro**: pede ao serviço para tentar de novo, por dentro do app.
4. Se está tudo bem: não faz mais nada.

Detalhes fixados:

- Alarme: `setExactAndAllowWhileIdle` com `ELAPSED_REALTIME_WAKEUP`. O alvo é o próprio `WatchdogReceiver`, que não é exportado.
- "Serviço vivo" é um sinal do próprio processo, que o serviço liga ao nascer e desliga ao ser encerrado. Em um processo recém-criado ele começa desligado.
- **Onde o alarme é armado:** quando o serviço nasce; a cada toque; no `BootReceiver` (ao ligar o aparelho e ao atualizar o app), mesmo que o serviço não consiga iniciar; e quando a tela do app é aberta (cobre o caso depois de um "forçar parada" e depois de o dono conceder a dispensa).
- **Sem a dispensa de bateria:** o alarme exato não é permitido. O vigia arma um alarme folgado no lugar (sem travar), e a tela e a notificação mostram o aviso da seção 8. Nesse estado o vigia não cumpre o alvo.
- **O contador de "religou" só sobe quando o serviço nasce de fato** a partir de um pedido do vigia (quem conta é o serviço, ao nascer com essa marca). Pedido recusado conta à parte, como recusa. Assim um agente morto, com o Android recusando o início a cada minuto, nunca aparece como "religado".
- O `WatchdogReceiver` roda na thread principal do app. O "tentar de novo" do passo 3 passa pela thread de trabalho do serviço; o vigia nunca chama o `NativeAgent` direto.
- A regra do passo 2 a 4 é uma função pura (entra "serviço vivo?" e o estado do núcleo; sai "nada", "iniciar serviço" ou "tentar de novo"), com teste que roda no PC.
- O contador de religamentos, a data do último, o número de recusas e o último motivo de recusa ficam guardados no aparelho e sobrevivem a reinícios.
- Cada ocorrência (religou, recusado, tentou de novo) vai para o registro do Android com a marca `RemDesk`. Toque sem novidade não é registrado, a não ser durante o teste da seção 9.

## 8. O que o dono vê

Na tela do app (a tela definitiva é da Tarefa 9; o vigia acrescenta estas linhas):

```
Vigia: ativo
O vigia religou o agente 2 vezes. Última: 12/12/2026, 03:14
```

ou, sem a dispensa de bateria:

```
Vigia: sem a dispensa de bateria, o agente não volta sozinho se cair.
```

ou, quando o Android recusou o religamento:

```
Vigia: o Android recusou religar o agente 14 vezes. Motivo: <texto do sistema>
```

A notificação ganha a frase de aviso quando falta a dispensa. Com zero religamentos, a segunda linha é "O vigia ainda não precisou agir."

## 9. Riscos a tirar do caminho primeiro

O primeiro passo do plano é um teste no S22, com o mínimo de código, antes de construir o resto. **Como medir:** dar o comando (matar ou travar), **não mandar mais nada ao aparelho durante a espera** (nem página, nem `adb shell`, nem `adb logcat` aberto) e só depois ler o registro de uma vez (`adb logcat -d -s RemDesk`). Qualquer pedido de fora acorda o aparelho e esconderia um alarme que não acorda.

| Risco | Como testar | Se falhar |
|---|---|---|
| V0. Mesmo com a dispensa, o Android não deixa o app agendar alarme exato | Conceder a dispensa e ler o que `canScheduleExactAlarms()` devolve | Parar e levar ao dono: ele concederia "Alarmes e lembretes" à mão |
| V1. O alarme não consegue iniciar o serviço a partir do segundo plano, mesmo com a dispensa | Conceder a dispensa; com a tela apagada, matar o processo (`run-as … kill -9`) e, em outra rodada, travar o app (`am crash`); conferir que o alarme continua agendado (`dumpsys alarm`) e que o serviço volta | Parar e levar ao dono a reserva E |
| V2. O alarme não toca de minuto em minuto com a tela apagada | Deixar 30 minutos com a tela apagada e ler os horários dos toques | Se o intervalo real passar de 2 minutos, parar e levar ao dono |
| V3. Depois de duas travadas seguidas o Android deixa de entregar o alarme ao app | Travar duas vezes em seguida e esperar | Registrar como limite conhecido |

Na Tarefa 8, a dispensa de bateria sozinha não fez o Android religar o serviço. O vigia é um caminho diferente (o app pede o início, em vez de esperar o Android), mas por isso V1 não é dado como certo.

## 10. Como saber que está pronto

1. Testes Kotlin da regra do vigia passam no PC.
2. No S22, com a dispensa e a tela apagada: matar o processo e o agente volta em até 2 minutos, medido pelo registro. Repetir três vezes.
3. Travar o app (`am crash`): o agente volta.
4. Sem a dispensa: a tela e a notificação mostram o aviso e o app não trava.
5. Com outro programa segurando a porta 8765: liberada a porta, o agente volta sozinho em até 2 minutos, sem toque em "Iniciar serviço".
6. A tela mostra o contador e a data depois de um religamento. Um pedido recusado não aumenta o contador de religamentos.
7. Depois de "forçar parada" o agente **não** volta (limite conhecido); abrir o app rearma o vigia.
8. O teste de reinício do aparelho (aceite 4 da Tarefa 10) confere também que o vigia está armado. O teste de sete dias (aceite 6) lê o contador no fim.

## 11. Ordem

Depois da Tarefa 9 e antes da Tarefa 10. A Tarefa 9 cria a tela e o pedido de dispensa de bateria, que o vigia usa; a Tarefa 10 é o aceite e deve rodar com o vigia instalado. O vigia terá um plano próprio, curto.

## 12. Decisões minhas, para o dono conferir

| Decisão | Custo se estiver errada |
|---|---|
| Técnica A (alarme exato de 1 minuto) | Se não funcionar no S22, o teste da seção 9 mostra antes de construir o resto |
| O vigia também tenta de novo quando o núcleo está parado por erro | Um erro permanente gera uma tentativa por minuto (barata) |
| O vigia não testa se a página responde | Um agente travado com o processo vivo fica fora do ar até alguém intervir |
| Contador e data na tela do app; nada na página | Para ver o contador é preciso olhar o S22 |
| Intervalo fixo de 60 s, sem ajuste na tela | Mudar exige atualizar o app |
| Na bateria (queda de energia) o alvo de 2 minutos não é prometido | O Android pode espaçar os alarmes; não foi medido |
| Feito depois da Tarefa 9 | A Tarefa 9 vai para o aparelho ainda sem vigia |

## 13. O que o dono precisa fazer

- Conceder a dispensa de bateria ao RemDesk no S22, quando a tela da Tarefa 9 pedir. Sem ela o vigia não funciona.

## 14. Fica a critério de quem constrói

- Onde guardar o contador (por exemplo, preferências do app).
- Nomes de classes e funções além de `WatchdogReceiver`.
- Como o vigia pede ao serviço vivo para tentar de novo.
- O texto exato do registro.
- Como tratar aparelhos abaixo do Android 12, em que a consulta de alarme exato não existe (o app aceita do Android 10 em diante; o S22 está no 15).
