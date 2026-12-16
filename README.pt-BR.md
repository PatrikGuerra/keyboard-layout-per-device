<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
  <img src="assets/logo-light.svg" alt="Keyboard Layout Per Device" width="480">
</picture>

**Cada teclado com o seu layout. Automaticamente.**

[![CI](https://github.com/PatrikGuerra/keyboard-layout-per-device/actions/workflows/ci.yml/badge.svg)](https://github.com/PatrikGuerra/keyboard-layout-per-device/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/PatrikGuerra/keyboard-layout-per-device?color=4338CA)](https://github.com/PatrikGuerra/keyboard-layout-per-device/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-7C3AED.svg)](LICENSE)
![Plataforma: Windows](https://img.shields.io/badge/plataforma-Windows-0078D4)
![Feito em Rust](https://img.shields.io/badge/feito%20em-Rust-DEA584)

[Baixar](https://github.com/PatrikGuerra/keyboard-layout-per-device/releases/latest) · [Configurar](#configuração-inicial) · [English](README.md)

</div>

---

## O problema

Você usa mais de um teclado. O do notebook é português (ABNT2) e o USB é americano (US). O Windows guarda um layout só por idioma ou por janela, então você troca na mão, toda vez. A Área de Trabalho Remota (RDP) e os reinícios pioram isso.

## A solução

O Keyboard Layout Per Device observa **qual teclado físico** mandou a tecla e troca o layout da janela em foco para o que você escolheu para aquele teclado.

| Você aperta uma tecla no | O layout vira |
|---|---|
| Teclado do notebook | Português (Brasil ABNT2) |
| Teclado USB | Inglês (EUA) |

## Destaques

| | |
|---|---|
| **Minúsculo** | Um `.exe` de uns 170 KB e 1,5 MB de memória |
| **Sem custo de instalação** | Sem instalador, sem runtime, sem admin |
| **Privado** | Lê só a identidade do teclado, nunca as teclas. Sem rede, a não ser quando você clica em **Check for updates** |
| **Discreto** | Troca só a janela em foco. O idioma padrão do Windows não muda |
| **Entende o RDP** | Não faz nada dentro da Área de Trabalho Remota, onde o layout segue o cliente |
| **Qualquer layout** | Funciona com dois layouts do mesmo idioma, como ABNT e ABNT2 |

## Configuração inicial

1. Baixe `keyboard-layout-per-device-vX.Y.Z-x86_64-pc-windows-msvc.exe` na [última versão](https://github.com/PatrikGuerra/keyboard-layout-per-device/releases/latest). O arquivo `.sha256` ao lado serve para conferir o download.
2. Coloque em uma pasta onde você pode gravar, por exemplo `C:\Tools\KeyboardLayoutPerDevice`, e renomeie para `keyboard-layout-per-device.exe`. Com o nome fixo, o **Start with Windows** continua funcionando depois de atualizar. O `layouts.ini` é salvo ao lado dele.
3. Execute. Um ícone aparece na bandeja. O exe não é assinado, então o SmartScreen pode avisar.

Todos os layouts que você quer usar já precisam estar instalados no Windows (Configurações > Hora e idioma > Idioma e região).

### Ensine seus teclados

1. No primeiro teclado, troque para o layout que você quer nele (por exemplo `Win+Espaço`).
2. Clique com o botão direito no ícone da bandeja e escolha **Learn next keyboard**.
3. Aperte qualquer tecla nesse teclado.
4. Repita para os outros teclados.

Pronto. Clique com o botão direito no ícone e escolha **Start with Windows** para ele abrir depois de reiniciar.

### Menu da bandeja

| Item | O que faz |
|---|---|
| Learn next keyboard | Guarda o layout atual para o próximo teclado em que você digitar |
| Open layouts.ini | Abre o arquivo de configuração. As mudanças valem quando você troca de teclado |
| Start with Windows | Liga ou desliga a inicialização com o seu usuário |
| Check for updates | Pergunta ao GitHub qual é a última versão, só quando você clica. Um balão diz se você está em dia. Se houver versão nova, clique no balão ou em **Download vX.Y.Z** neste menu para abrir a página da versão |
| Exit | Fecha o programa |

## Configuração

O `layouts.ini` tem uma linha por teclado: o caminho do dispositivo e o código do layout (KLID, 8 dígitos hex).

```ini
# caminho do teclado = KLID do layout
\\?\hid#vid_046d&pid_c31c#7&2a3f&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd} = 00010416
\\?\hid#vid_04d9&pid_0169#7&1c8d&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd} = 00000409
```

| KLID | Layout |
|---|---|
| `00010416` | Português (Brasil ABNT2) |
| `00000416` | Português (Brasil ABNT) |
| `00000409` | Inglês (EUA) |
| `00020409` | Inglês (EUA Internacional) |

O arquivo é fácil de copiar para outro PC, mas os caminhos mudam de máquina para máquina. Lá, use **Learn next keyboard**.

Rode o exe com `--debug` para gravar o `debug.log` ao lado dele. Ele lista cada teclado visto e o layout escolhido.

### Área de Trabalho Remota (RDP)

Numa sessão RDP o Windows mostra um teclado virtual só, então o teclado físico do cliente não aparece. O layout é escolhido **por computador cliente**. A linha começa com `rdp:` e o nome do computador cliente (em minúsculas), ou `rdp:*` para qualquer cliente:

```ini
rdp:laptop-a = 00000409
rdp:* = 00010416
```

- Conecte pelo RDP, use **Learn next keyboard** e aperte uma tecla. A linha `rdp:<nome do cliente>` é salva com o layout que você tem na hora.
- Sem linha que combine, o programa não faz nada no RDP e o layout segue o cliente, como o Windows faz por padrão.
- As teclas do teclado físico deste PC continuam usando as linhas de dispositivo.
- Foi testado com um nome de cliente simulado, não com uma conexão RDP de verdade.

## Como funciona

```
tecla apertada
  -> o Windows manda WM_INPUT (Raw Input) com o ID do teclado
  -> o programa descobre o caminho do dispositivo
  -> procura o layout dele no layouts.ini
  -> se a janela em foco usa outro layout,
     envia WM_INPUTLANGCHANGEREQUEST para ela
```

Notas de projeto e fases: [PLAN.md](PLAN.md).

## Limites conhecidos

- A primeira tecla logo depois de mudar de teclado pode sair com o layout antigo. O Windows entrega a tecla antes de processar a troca.
- Teclado sem linha no `layouts.ini` fica como está. Um layout que está no `layouts.ini` mas não está instalado no Windows é ignorado, com um aviso só uma vez.
- Se você troca o layout na mão, ele fica assim até você digitar em outro teclado ou mudar de janela.
- Só roda uma cópia por usuário. Abrir de novo mostra o aviso "Already running".

### Casos que o programa não resolve

| Caso | O que acontece | O que fazer |
|---|---|---|
| Teclado USB em outra porta | Muitos teclados ganham outro caminho | Ensine de novo na porta nova |
| Teclado Bluetooth pareado de novo | O caminho pode mudar | Ensine de novo |
| Dois teclados no mesmo receptor sem fio | Podem parecer um teclado só | Use um layout para os dois |
| Teclas enviadas por programa (Synergy, Input Leap, Mouse Without Borders, AutoHotkey, teclado virtual) | Nenhum teclado físico manda a tecla, então nada troca | Troque na mão |
| Janelas como administrador | O Windows bloqueia o pedido de um programa comum | Rode este programa como administrador também |
| Jogos, principalmente em tela cheia | Muitos ignoram o pedido de troca | Troque antes de abrir o jogo |
| Menu Iniciar, busca, apps da Store, consoles e terminais | Não testado | Conte o que acontece |
| Antivírus | Pode desconfiar de um programa que observa teclados | O código é aberto. A única chamada de rede é a verificação de atualização que você clica, para `api.github.com`, e ela não envia dados sobre você |
| Dois teclados no mesmo computador cliente do RDP | O Windows mostra um teclado virtual só na sessão remota, então os dois ficam com o mesmo layout | Use um layout por computador cliente |

## Compilar

```
cargo build --release
```

O binário fica em `target/release/keyboard-layout-per-device.exe`. O CI do GitHub Actions roda `cargo fmt`, `clippy` e `cargo test`, compila o exe no Windows e informa tamanho e memória. Enviar uma tag como `v0.2.0` publica uma versão.

## Referências

Inspirado no [RightKeyboard](https://github.com/gmcouto/RightKeyboard) e no [artigo do CodeProject](http://www.codeproject.com/Articles/20994/Using-multiple-keyboards-with-different-layouts-on) em que ele se baseia. Este projeto é uma nova implementação em Rust.

## Licença

[MIT](LICENSE) © 2026 Patrik Guerra
