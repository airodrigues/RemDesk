# RemDesk — janela de estatísticas (design curto)

Data: 2026-12-15. Situação: **aprovado pelo dono em 2026-12-15 ("Aprovo")**.

## Intenção

O dono quer ver, com números e ao vivo, o que o RemDesk está fazendo de verdade: de onde vem o atraso, se o quadro completo sai mesmo no intervalo configurado (3.600 quadros, valor nunca conferido na placa) e o que acontece com a imagem quando um arquivo está passando. Serve para conferir o que hoje ele só sabe por explicação e para comparar situações (Wi-Fi × 5G, com e sem arquivo).

## Objetivos

- O painel "Diagnóstico" do menu ⋯ vira a janela **"Estatísticas"**, atualizada uma vez por segundo, com números e **dois gráficos pequenos do último minuto** (atraso e internet).
- Mostrar os números do lado do desktop, que hoje não chegam à página.

## Fora do escopo

- Guardar números (arquivo, histórico, botão de copiar): **só ao vivo** (decisão do dono, opção "a").
- Analisar quadro a quadro (decisão do dono pelo resumo por segundo).
- Mudar o comportamento do vídeo, do som ou dos arquivos. A janela só observa.

## Anti-objetivos

- A medição não pode piorar o atraso nem a imagem: só contadores baratos no caminho do vídeo; nada de cópia ou cálculo pesado por quadro.
- **Com a janela fechada, nada circula** entre o ajudante, o serviço e a página.
- O registro do programa continua sem conteúdo nem nomes.

## Caminhos considerados

1. **Resumo por segundo (escolhido pelo dono).** O ajudante soma contadores do vídeo; com a janela aberta, manda ao serviço um resumo a cada segundo; o serviço junta a fila e os arquivos e manda tudo à página numa mensagem. Não mexe no formato dos quadros. As partes do atraso são médias do segundo.
2. Mais horários em cada quadro de vídeo. Mais preciso, mas muda o formato dos quadros dos dois lados, acrescenta bytes em todo quadro mesmo com a janela fechada e ainda precisaria do resumo para o resto.
3. Só o que a página enxerga e o resto no registro. Não mostra ao vivo o que o dono quer. Descartado.

## Como funciona

**Pedido.** Abrir a janela manda `{"t":"stats","on":true}`; fechar manda `on:false`. Numa reconexão com a janela aberta, a página pede de novo. O serviço repassa ao ajudante (`ToHelper`), que só então manda o resumo (`FromHelper`). No modo de desenvolvimento (tudo num processo só) o servidor lê o resumo direto.

**Resumo do ajudante (por segundo):**
- quadros capturados, comprimidos e descartados;
- tempo de compressão médio e pior (ms);
- taxa pedida à placa (kbit/s);
- quadros completos no segundo e o **motivo do último**: conexão (compressor novo), troca de monitor, captura voltou (tela segura, bloqueio, resolução), a página pediu (erro de descompressão), o primeiro não era completo, ou o intervalo normal (completo que saiu sem ninguém pedir);
- o **intervalo que a placa aceitou**, lido de volta da placa (`GetValue` de `CODECAPI_AVEncMPVGOPSize`) depois de configurar; "não informado" se a placa não responder;
- nome do compressor e resolução.

**O serviço acrescenta:**
- **fila no desktop**: para cada quadro, (hora em que foi escrito na conexão − hora da captura que vai no cabeçalho do quadro) − compressão média; média e pior do segundo;
- **arquivos**: bytes subindo e descendo no segundo (envio e download HTTP);
- e manda à página `ServerMsg::Stats` com tudo.

**A página calcula e mostra:**
- **Atraso** total (o que já mede hoje: captura → descomprimido) e as partes: compressão, fila, "rede + tela" (= total − compressão − fila) e ida e volta do ping. Gráfico do último minuto.
- **Internet** recebida (Mbit/s) e a taxa pedida. Gráfico do último minuto.
- **Quadros** por segundo capturados, comprimidos, descartados e desenhados.
- **Completos**: quantos no último minuto, há quantos segundos o último, o motivo, e o valor da placa.
- **Compressor** e resolução.
- **Som**, cliques e teclas: como hoje.
- **Arquivo**: "subindo"/"descendo" com a velocidade, ou "nenhum".

Rascunho visto pelo dono:

```
┌ Estatísticas ─────────────────────────┐
│ Atraso 48 ms  ▁▂▂▁▇▂▁▁  (último minuto)│
│  compressão 4 · fila 1 · rede+tela 31  │
│  ping ida e volta 24                   │
│ Internet 8,1 Mbit/s ▃▃▄▃▃▇▃  pedido 8  │
│ Quadros 58/s · descartados 0           │
│ Completos: 1 no último min · último há │
│  12 s (troca de monitor) · placa: 3600 │
│ Arquivo: subindo, 42 Mbit/s            │
└────────────────────────────────────────┘
```

## Escolhas do agente (para o dono conferir)

- O item do menu passa a se chamar "Estatísticas"; a janela fica sobre a imagem, no mesmo canto do painel de hoje, e aparece também no celular (com letra menor).
- Os gráficos são desenhados à mão num `canvas` (sem biblioteca de fora), 60 pontos cada.
- "Rede + tela" é uma conta (total − compressão − fila) e herda o erro do acerto de relógios pelo ping; a janela diz "aprox.".
- Na abertura do compressor, o registro ganha uma linha com quais ajustes a placa recusou (só nomes de ajustes, sem conteúdo).

## O que fica para quem constrói

- Formato exato das mensagens novas (`ClientMsg::Stats`, `ServerMsg::Stats`, `ToHelper`/`FromHelper`), com testes de ida e volta no núcleo.
- Uma peça pura no núcleo que acumula o segundo (médias, piores, contagens) e é testada sozinha.
- Testes: o motivo do quadro completo é registrado em cada caso; o resumo só sai com a janela aberta; a fila é calculada a partir do cabeçalho do quadro.
- Conferência no navegador embutido em modo de desenvolvimento; depois reinstalar (com o "pode reinstalar" do dono) e olhar a janela no notebook com e sem arquivo passando.
