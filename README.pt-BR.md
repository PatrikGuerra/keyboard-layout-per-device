# Keyboard Layout Per Device

[English](README.md)

Um programa pequeno de bandeja para Windows que troca o layout do teclado conforme **o teclado físico** em que você digita.

Exemplo: o teclado do notebook é ABNT2 e o teclado USB é inglês (US). Aperte uma tecla no USB e o layout vira US. Aperte no notebook e volta para ABNT2.

O Windows não faz isso sozinho: ele só lembra o layout por idioma ou por janela.

- Um `.exe` de uns 170 KB, uns 1,5 MB de memória privada, sem instalador, sem runtime, sem admin, sem rede.
- Só lê a **identidade** do teclado (Raw Input do Windows). O que você digita nunca é lido nem guardado.
- Troca só o layout da janela em foco. O idioma padrão do Windows não muda.
- Não faz nada dentro de uma sessão de Área de Trabalho Remota (RDP). Lá o layout segue o cliente.

## Instalar

1. Baixe `keyboard-layout-per-device.exe` na [última versão](../../releases/latest) (ou nos artefatos de uma execução do CI).
2. Coloque em uma pasta onde você pode gravar (por exemplo `C:\Tools\KeyboardLayoutPerDevice`). O `layouts.ini` é salvo ao lado dele.
3. Execute. Um ícone aparece na bandeja. O exe não é assinado, então o SmartScreen pode avisar.

## Configurar cada teclado

Todos os layouts que você quer usar já precisam estar instalados no Windows (Configurações > Hora e idioma > Idioma e região).

1. No primeiro teclado, troque para o layout que você quer nele (por exemplo com `Win+Espaço`).
2. Clique com o botão direito no ícone da bandeja e escolha **Learn next keyboard**.
3. Aperte qualquer tecla nesse teclado. O par (teclado, layout) é salvo.
4. Repita para os outros teclados.

Depois disso o layout segue o teclado que você usa. No menu da bandeja há também **Start with Windows**.

### `layouts.ini`

```ini
# caminho do teclado = KLID do layout (8 dígitos hex)
\\?\hid#vid_046d&pid_c31c#7&2a3f&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd} = 00010416
\\?\hid#vid_04d9&pid_0169#7&1c8d&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd} = 00000409
```

`00010416` é Português (Brasil ABNT2) e `00000409` é US. As edições valem quando você muda de teclado. Rode o exe com `--debug` para gravar o `debug.log` ao lado dele.

## Limites

- A primeira tecla logo depois de mudar de teclado pode sair com o layout antigo. O Windows entrega a tecla antes de processar a troca.
- Algumas janelas ignoram o pedido de troca (alguns jogos, janelas como administrador se este programa não estiver como administrador).
- Teclado sem linha no `layouts.ini` fica como está.
- Se você troca o layout na mão, ele fica assim até você digitar em outro teclado.

## Compilar

```
cargo build --release
```

O CI (GitHub Actions) roda `cargo fmt`, `clippy`, `cargo test` e compila o exe no Windows. Enviar uma tag como `v0.1.0` publica uma versão.

Notas de projeto: [PLAN.md](PLAN.md). Licença: [MIT](LICENSE).
