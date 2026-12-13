# RemDesk — contexto para agentes

Qualquer agente (Claude Code, ChatGPT/Codex, Antigravity ou outro) lê este arquivo antes de começar. A memória do projeto fica em `docs/`: **leia primeiro `docs/INDEX.md`** e depois só os arquivos que a tarefa pede.

## Regras para qualquer agente

1. **Fale com o dono em português**, em linguagem simples, explicando termos técnicos quando aparecerem.
2. **Mantenha a memória atualizada.** Depois de cada ação ou mudança relevante, atualize o arquivo `.md` da área em `docs/`. Sem repetir informação entre arquivos; se uma decisão mudar, corrija o texto antigo.
3. **Antes de encerrar ou compactar a conversa**, atualize `docs/SPRINT_ATUAL.md`, `docs/ERROS_E_CORRECOES.md` e os demais arquivos relevantes com o estado atual.
4. **Antes de tarefas sensíveis ou recorrentes** (instalar, mexer na rede, rodar testes, aceite com o dono), consulte `docs/ERROS_E_CORRECOES.md`. Todo erro novo entra lá com causa, correção e regra.
5. **O RustDesk é só referência de funcionalidade.** Nenhum código dele pode ser copiado (licença AGPL-3.0). Todo o código do RemDesk é escrito do zero.
6. **Nada é construído sem o design aprovado pelo dono.** Fluxo: conversa → design escrito → aprovação → plano → código com testes.
7. **Peça autorização antes de instalar ou reinstalar qualquer coisa** no computador do dono ou de mudar configurações do sistema. Cada autorização vale só para aquela ação.
8. **Economize o crédito do dono:** implemente direto, tarefa por tarefa, sem delegar a subagentes. Sessões curtas, uma por assunto.
9. **Não referencie os arquivos de `docs/` com `@`** neste arquivo nem no `CLAUDE.md`: isso faria todos serem carregados em toda conversa.
