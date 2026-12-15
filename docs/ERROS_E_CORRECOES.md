# Erros e correções

Consultar antes de tarefas sensíveis ou recorrentes. Formato: erro → causa → correção → regra.

1. **Avisos do firewall do Windows durante os testes.** `cargo test --workspace` roda os testes da fase 1, que escutam em `0.0.0.0`; o dono respondeu "Permitir" e voltaram regras para `target\`. Correção: apagadas (elevado). **Regra:** testar a fase 2 com `cargo test -p remdesk-host -p remdesk-host-core`; se o aviso aparecer, responder Cancelar.
2. **`netsh interface ipv4 add address` tirou o IP do notebook (G4).** O comando desliga o DHCP do adaptador. Correção: `netsh interface ipv4 set address "Wi-Fi" dhcp`. **Regra:** para IP extra, usar `dhcpstaticipcoexistence=enabled` e desfazer no fim.
3. **Primeira instalação do serviço não aconteceu.** A saída passava por outro programa e a pergunta do instalador não lia a resposta. **Regra:** rodar `remdesk install` elevado (`Start-Process powershell -Verb RunAs`), sem redirecionar a saída; conferir o hash do instalado contra o compilado.
4. **Compilação travou.** O `remdesk.exe` de desenvolvimento estava rodando e segurava o arquivo. **Regra:** parar o programa de teste antes de compilar.
5. **Instalador recusa o programa compilado.** `D:\` dava "Usuários autenticados: Modificar" por herança. Correção: herança cortada em `D:\IA\RemDesk`. **Regra:** não religar a herança (`icacls /inheritance:e` reabre a falha).
6. **"Tamanho real" automático gravado e aplicado a todos os monitores (escala).** O monitor 2 ficou pequeno no meio da tela e o notebook guardou a escolha. Correção: `deb3f5f`. **Regra:** escolha automática da página vale só onde se aplica e nunca é gravada como preferência do dono.
7. **Corrigi o problema errado (monitor 2).** Implementei a regra de largura antes de entender que o incômodo era o tamanho na página. **Regra:** antes de corrigir a partir de um relato, confirmar com o dono o sintoma exato (pedir print) e reproduzir.
8. **Teste de aceite inconclusivo.** O dono entrou de novo antes de eu conferir a volta da escala. **Regra:** quando o teste depende de um estado, dizer "não faça X até eu confirmar".
9. **Instruções confusas no G7.** A primeira rodada não valeu. **Regra:** um teste por vez, uma instrução curta de cada vez, contagens de 10 s.
10. **`tailscale ip -4` devolvia endereço antigo com o Tailscale desligado.** **Regra:** ler o endereço de `tailscale status --json`, só com o estado `Running`.
11. **Toque pelo `adb` logo depois de acender a tela se perdia.** **Regra:** `sleep 1` entre `KEYCODE_WAKEUP` e o toque; conferir lendo a tela de novo.
12. **Commit feito com teste falhando (2026-12-15).** O comando juntava `cargo test …; echo exit $?; …; git commit …` sem condicionar o commit ao resultado; o teste `pagina_tem_os_textos_da_secao_7` (procurava "Diagnóstico") falhou e o commit saiu assim mesmo (`49e4d4d`, corrigido em `687a7c2`). **Regra:** ligar o commit ao teste com `cargo test … && git commit …` (ou `{ …; } || { …; }`), nunca com `;`.
