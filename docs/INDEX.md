# Índice da memória do RemDesk

Ler este índice primeiro e abrir só os arquivos que a tarefa pede. Atualizar o arquivo da área depois de cada mudança relevante, sem repetir informação entre arquivos.

| Arquivo | Conteúdo |
|---|---|
| `docs/SPRINT_ATUAL.md` | O que está em andamento, pendências e próximos passos. **Ler sempre.** |
| `docs/ERROS_E_CORRECOES.md` | Erros já cometidos e a regra para não repetir. **Ler antes de tarefas sensíveis** (instalar, rede, testes, aceite com o dono). |
| `docs/projeto.md` | O que é o projeto e as fases |
| `docs/decisoes.md` | Registro de decisões (data, decisão, quem, motivo) |
| `docs/codigo.md` | Onde ficam as coisas no repositório |
| `docs/ambiente.md` | Desktop, aparelhos, rede, ferramentas instaladas, RustDesk e custos |
| `docs/fase1-agente-s22.md` | Fase 1: agente no S22 que liga o desktop (estado, como compilar e instalar, `adb`, vigia, aceites) |
| `docs/fase2-portao0.md` | Fase 2: conversa de design e Portão 0 (histórico dos riscos R1 a R11) |
| `docs/fase2-etapas.md` | Fase 2: programa `remdesk` (tarefas 1 a 18, serviço, instalação, aceites) |
| `docs/fase2-extras.md` | Área de transferência, arquivos, som, mover janela, teclado do celular, escala do notebook, janela de estatísticas |
| `docs/instalar-em-outro-pc.md` | Passo a passo para instalar o RemDesk em mais um PC com Windows (sem instalador de clicar) |
| `docs/superpowers/specs/` | Documentos de design aprovados, um por funcionalidade |
| `docs/superpowers/plans/` | Planos de implementação |

Situação das fases: 1 entregue, faltam testes do dono e o aceite de sete dias; 2 entregue e instalada como serviço, faltam os aceites 18 e 19; depois da fase 2: texto, arquivos, som, mover janela e escala (esta em aceite); demais funcionalidades do RustDesk não iniciadas.

O `AGENTS.md` antigo, com todo o histórico num arquivo só, está no commit `deb3f5f` (`git show deb3f5f:AGENTS.md`).
