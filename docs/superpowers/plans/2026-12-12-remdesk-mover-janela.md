# Mover janela para o outro monitor — plano

> Execução nativa (superpowers:executing-plans). Spec: `docs/superpowers/specs/2026-12-12-remdesk-mover-janela-design.md`.

### Task 1: item do menu

**Files:** `crates/remdesk-host/assets/index.html`; teste `pagina_tem_os_textos_da_secao_7` em `crates/remdesk-host/src/server.rs`.

- [ ] Pôr "Mover janela para o outro monitor" na lista do teste dos textos; rodar `cargo test -p remdesk-host --bin remdesk pagina_tem_os_textos` → falha.
- [ ] Botão `m-mover` no menu, escondido quando `monitores.length < 2` (atualizar em `listaMonitores`). Ao clicar: fecha o menu; se a tela de senha está à vista, nada; senão manda pela fila normal (`enviar`) MetaLeft↓, ShiftLeft↓, ArrowRight↓↑, ShiftLeft↑, MetaLeft↑ (com `meta`/`ctrl`/`alt`/`altgr` coerentes), e depois `{"t":"monitor","id": <monitor seguinte na lista, circular>}`, atualizando o seletor como o `change` dele faz.
- [ ] Teste passa; `node --check` no script; commit.
- [ ] [AUTORIZAÇÃO] reinstalar o serviço; o dono confere pelo notebook e pelo S25; atualizar `AGENTS.md`.
