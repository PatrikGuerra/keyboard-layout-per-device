# KeyboardLayoutPerDevice — Plano

## O que é

Um programa pequeno para Windows que troca o layout do teclado (por exemplo ABNT2 ou US) conforme **qual teclado físico** você está usando.

Exemplo: o teclado do notebook é ABNT2 e um teclado USB é inglês (US). Você aperta uma tecla no USB, e o layout vira US. Aperta no notebook, e volta para ABNT2.

O Windows não faz isso sozinho. Ele só troca o layout por idioma ou por janela.

## Por que não usar o que já existe

Os projetos analisados estão em `C:\projetos\PerKeyboardLayout`.

| Projeto | Problema |
|---|---|
| RightKeyboard (C#, sem manutenção) | Muda o idioma padrão do Windows a cada troca. Não trata RDP. Só aceita um layout por idioma. Abre uma janela na primeira tecla. |
| keyboard-layout-switcher (Python) | Troca ao ligar ou tirar um USB, não ao digitar. Com dois teclados ligados, escolhe só o primeiro. Exige Flask, WMI e um servidor local. |

## Objetivos

1. Troca o layout quando a tecla vem de outro teclado.
2. Troca só a janela em uso. Não muda o padrão do Windows.
3. Não faz nada numa sessão RDP. Lá vale o teclado do outro PC.
4. Aceita qualquer layout instalado, mesmo dois no mesmo idioma.
5. Leve: meta de menos de 3 MB de memória e menos de 300 KB de `.exe`.
6. Sem instalador, sem runtime, sem rede, sem admin.
7. Configuração em um arquivo de texto fácil de copiar para outro PC.

## Fora do escopo

- Tela gráfica de configuração.
- Ler ou guardar o que você digita. O programa só vê **qual teclado** mandou a tecla.
- Troca de layout no teclado virtual ou no console.
- macOS e Linux.

## Como funciona

```
tecla apertada
   -> Windows manda WM_INPUT (Raw Input) com o ID do teclado
   -> programa acha o nome do teclado (caminho do dispositivo)
   -> procura o layout desse teclado na configuração
   -> se for diferente do layout atual da janela em foco:
        manda WM_INPUTLANGCHANGEREQUEST para essa janela
```

Peças:

| Peça | Função |
|---|---|
| Janela escondida (message-only) | Recebe os avisos `WM_INPUT` |
| `RegisterRawInputDevices` com `RIDEV_INPUTSINK` | Recebe as teclas mesmo sem foco |
| `GetRawInputDeviceInfo` (`RIDI_DEVICENAME`) | Dá o nome estável do teclado |
| `GetKeyboardLayout` na thread da janela em foco | Layout atual |
| `LoadKeyboardLayout` + `PostMessage(WM_INPUTLANGCHANGEREQUEST)` | Troca o layout da janela |
| `GetSystemMetrics(SM_REMOTESESSION)` | Detecta RDP; se for RDP, não troca |
| Ícone na bandeja (`Shell_NotifyIcon`) | Menu: aprender, sair, abrir configuração |

Regras:
- Um teclado é reconhecido pelo **caminho do dispositivo** (ex.: `\\?\HID#VID_046D&PID_C31C...`), e não pelo número da sessão. Assim sobrevive a reinício e a plugar de novo.
- O teclado virtual do RDP aparece como outro caminho. Mesmo assim, em sessão RDP o programa não troca nada.
- Só troca quando o layout é diferente. Evita trocar a cada tecla.
- Não grava nada além da configuração.

## Configuração

Arquivo `layouts.ini`, ao lado do `.exe`:

```ini
# nome do teclado = layout (KLID de 8 dígitos)
# 00010416 = ABNT2, 00000409 = US
\\?\HID#VID_046D&PID_C31C#7&2a3f&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd} = 00010416
\\?\HID#VID_04D9&PID_0169#7&1c8d&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd} = 00000409
```

- `00010416` é o ABNT2 (pt-BR). `00000409` é o US.
- Linhas que começam com `#`, `;` ou `[` são ignoradas. Comentário no fim da linha não existe.
- Teclado sem entrada no arquivo: o programa não troca nada e fica quieto.

### Aprender um teclado (sem janela na tela)

1. Troque o layout na mão para o que você quer neste teclado.
2. Clique com o botão direito no ícone da bandeja e escolha **Aprender próximo teclado**.
3. Aperte uma tecla no teclado.
4. O programa grava o par (teclado, layout atual) no `.ini`.

## Tecnologia

- **Rust**, crate `windows-sys` (sem outras dependências de execução).
- `Cargo.toml` com `opt-level = "z"`, `lto = true`, `panic = "abort"`, `strip = true`, `codegen-units = 1`.
- Subsistema `windows` (sem janela de console).
- Código, nomes e comentários em inglês. Documentação em português.

### Ferramentas que faltam neste PC

Em 2026-12-06 o Rust **não está instalado** e não há linker (`link.exe`).

Para compilar é preciso um destes:
- **A (recomendada):** `rustup` com o alvo `x86_64-pc-windows-msvc` + *Visual Studio Build Tools* (carga de trabalho C++). Mais de 2 GB.
- **B:** `rustup` com o alvo `x86_64-pc-windows-gnu` + MinGW-w64. Menor, mas o `.exe` costuma ser maior.

Instalar isso precisa da sua aprovação.

## Fases

| Fase | Entrega | Como validar |
|---|---|---|
| R0 | Projeto Rust criado, compila, janela escondida, sai pelo menu | `cargo build --release`; o `.exe` abre e fecha |
| R1 | Receber `WM_INPUT` e escrever o nome do teclado num log (modo `--debug`) | Apertar teclas em 2 teclados e ver 2 nomes |
| R2 | Ler `layouts.ini` e trocar o layout da janela em foco | Digitar em dois teclados e ver a troca no Bloco de Notas |
| R3 | Ícone na bandeja + "Aprender próximo teclado" | Aprender 2 teclados sem editar o `.ini` à mão |
| R4 | Ignorar sessão RDP | Entrar pelo RDP e ver que nada troca |
| R5 | Iniciar com o Windows (chave `Run` do usuário, opcional) e README | Reiniciar e conferir |
| R6 | Medir memória e tamanho; testes das partes sem Windows (ler `.ini`) | Memória < 3 MB; `cargo test` passa |

Uma branch por fase, em pilha, se o projeto for para o Git.

## Riscos

| Risco | O que fazer |
|---|---|
| A primeira tecla depois de trocar de teclado pode sair com o layout antigo | Aceitar. Aviso no README |
| Alguns apps (jogos, apps elevados) ignoram `WM_INPUTLANGCHANGEREQUEST` | Documentar. Apps como admin precisam do programa como admin |
| Alguns teclados USB (receptor sem fio) aparecem com mais de um caminho | Guardar todos os caminhos aprendidos para o mesmo layout |
| RDP: o teclado virtual muda de nome | Já coberto: não troca em sessão remota |
| Antivírus pode estranhar um `.exe` novo que lê teclados | Código aberto, sem rede, e o README explica que só lê o ID do teclado |

## Como saber que deu certo

- Notebook ABNT2 e teclado USB US: digitar `;` e `/` dá o resultado certo em cada um, sem trocar na mão.
- Reiniciar o PC não deixa o teclado em inglês no notebook.
- Pelo RDP, o teclado inglês do cliente continua funcionando.
- O Gerenciador de Tarefas mostra menos de 3 MB.
