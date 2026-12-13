# Instalar o RemDesk em outro PC

Guia para pôr o RemDesk em mais um computador com Windows, com o que existe hoje (2026-12-13). Não há um instalador de clicar: o programa inteiro é um arquivo, o `remdesk.exe`, que se instala sozinho com um comando.

Só foi instalado e testado no desktop do dono (Windows 11 Pro, placa NVIDIA). Num PC diferente, conferir com calma os pontos de atenção no fim.

## O que o outro PC precisa

- Windows 11 (o Windows 10 não foi testado), com uma conta de administrador para a instalação.
- **Tailscale instalado e entrado na mesma conta do dono.** A rede do Tailscale do dono já tem o HTTPS ligado, então o PC novo consegue pedir o certificado dele sozinho.
- Uma placa de vídeo com compressão de vídeo H.264 (NVIDIA, AMD ou Intel dos últimos anos têm). Uma máquina virtual sem placa provavelmente não funciona.

## Passo a passo

1. **Gerar o programa** neste desktop: `cargo build --release -p remdesk-host`. O arquivo sai em `D:\IA\RemDesk\target\release\remdesk.exe`.
2. **Levar o `remdesk.exe` para o outro PC** (pelo próprio RemDesk, por pendrive ou pela rede) e deixá-lo na pasta `Downloads` da sua conta. Essa pasta serve porque só você e os administradores escrevem nela. O instalador recusa o programa vindo de uma pasta em que qualquer conta escreve (por exemplo, a raiz de um disco `D:\`): ver o item 5 de `docs/ERROS_E_CORRECOES.md`.
3. **Instalar:** abra o PowerShell **como administrador**, entre na pasta e rode:

   ```powershell
   .\remdesk.exe install
   ```

   Ele mostra o nome da máquina e o seu login do Tailscale e pergunta "Confirma esse dono?". Digite `s` e Enter. Depois ele copia o programa para `C:\Program Files\RemDesk`, cria a pasta de dados trancada `C:\ProgramData\RemDesk`, cria o serviço `RemDesk` (liga sozinho com o Windows e volta se cair) e o inicia.
4. **Criar a senha do RemDesk deste PC**, no mesmo PowerShell de administrador:

   ```powershell
   & "C:\Program Files\RemDesk\remdesk.exe" set-password
   ```

   Ele pede a senha duas vezes. Cada PC tem a sua senha.
5. **Entrar:** no notebook ou no celular, abra `https://<nome-do-pc>.tail7bce2d.ts.net` (o nome é o que o instalador mostrou como "Máquina"). Na primeira vez o certificado pode levar alguns segundos para sair.

## Atualizar, conferir e desinstalar

- **Atualizar para uma versão nova:** levar o `remdesk.exe` novo e rodar `.\remdesk.exe install` de novo como administrador. A configuração, a senha e o certificado ficam.
- **Conferir:** o registro fica em `C:\ProgramData\RemDesk\remdesk.log` (só o administrador lê).
- **Desinstalar:** `& "C:\Program Files\RemDesk\remdesk.exe" uninstall` como administrador. Apaga o serviço e as pastas dele.

## Pontos de atenção

- **Escala do notebook:** usa uma parte não documentada do Windows. Em outro PC pode não funcionar; nesse caso a página mostra "Não foi possível ajustar a escala do desktop." e o resto continua funcionando. Dá para desligar no menu ⋯.
- **Monitores:** a regra de ajustar só o monitor tão largo quanto a tela do notebook vale igual; os números de escala de cada monitor mudam de PC para PC.
- **Antivírus:** o programa não é assinado digitalmente; o Windows ou um antivírus pode avisar ou bloquear na primeira vez.
- **Firewall:** o instalador não cria regra de firewall. Neste desktop não foi preciso; num PC com outro firewall, conferir se o endereço do Tailscale abre.
