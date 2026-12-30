<p align="center"><a href="https://github.com/Linkmail16/LinkTok/releases/latest"><img src="docs/social.png" alt="LinkTok, un cliente nativo de TikTok para Windows y Linux, hecho en Rust"></a></p>

<p align="center">
  <a href="https://github.com/Linkmail16/LinkTok/releases/latest"><b>Descargar</b></a>&nbsp; · &nbsp;<a href="#qué-hace">Qué hace</a>&nbsp; · &nbsp;<a href="#es-segura-mi-cuenta">¿Es segura mi cuenta?</a>&nbsp; · &nbsp;<a href="#compílalo-tú">Compílalo</a>&nbsp; · &nbsp;<a href="README.md">English</a>
</p>

<p align="center">
  <a href="https://github.com/Linkmail16/LinkTok/releases/latest"><img src="https://img.shields.io/github/v/release/Linkmail16/LinkTok?style=for-the-badge&color=fe2c55&labelColor=161823&label=versión" alt="versión"></a>
  <img src="https://img.shields.io/badge/Windows%20%C2%B7%20Linux-161823?style=for-the-badge" alt="Windows, Linux">
  <img src="https://img.shields.io/badge/Rust-161823?style=for-the-badge&logo=rust&logoColor=white" alt="Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/GPL--3.0-161823?style=for-the-badge" alt="GPL-3.0"></a>
</p>

TikTok en su propia ventana, sin un navegador detrás. LinkTok tiene su propio reproductor y dibuja su propia interfaz, así que abre rápido y pesa poco.

<table align="center">
  <tr>
    <td align="center" width="260"><h1>90 %</h1><b>menos memoria</b><br>unos 50 MB en vez de 530</td>
    <td align="center" width="260"><h1>70 %</h1><b>menos procesador</b><br>cerca del 2 % en vez del 7 %</td>
    <td align="center" width="260"><h1>1</h1><b>proceso</b><br>en vez de 8</td>
  </tr>
</table>
<p align="center"><sub>Frente a tiktok.com en Edge, viendo Para ti en el mismo PC. <a href="#cómo-lo-medí">Cómo lo medí</a></sub></p>

> [!WARNING]
> **LinkTok no es oficial.** No está afiliado a TikTok ni a ByteDance, ni lo respaldan o patrocinan, y usar un cliente no oficial puede ir contra los términos de servicio de TikTok. [Lee esto antes de iniciar sesión](#es-segura-mi-cuenta).

## Qué hace

| | LinkTok | tiktok.com |
|---|:---:|:---:|
| Funciona sin navegador | **Sí** | No |
| Temas | **11** | Claro y oscuro |
| Quita los LIVE de tu feed | **Sí** | No |
| Descarga sonidos | **Sí** | No |
| `Ctrl+K` para ir a cualquier chat, página o ajuste | **Sí** | No |
| Se pone en pausa si tu conexión cambia de país, para cuidar tu cuenta | **Sí** | No |
| Subir videos, republicar, colecciones, mandar regalos | Todavía no | **Sí** |


<table>
  <tr>
    <td width="50%" valign="top"><img src="docs/feed-dark.png" alt="El feed Para ti"><br><b>El feed de siempre</b><br>Para ti, Siguiendo, Amigos, Explorar, búsqueda, historias, publicaciones de fotos y subtítulos. Tú eliges la calidad y la velocidad, y puedes quitar los LIVE.</td>
    <td width="50%" valign="top"><img src="docs/messages.png" alt="Mensajes"><br><b>Mensajes completos</b><br>Chats privados y grupos, respuestas, reacciones, fotos, videos, stickers, rachas, burbujas y fondos. Lo que dejas a medias te espera en cada chat.</td>
  </tr>
  <tr>
    <td valign="top"><img src="docs/live.png" alt="Una sala LIVE"><br><b>LIVE</b><br>Chat, invitados, regalos y mejores espectadores. Solo entras a una sala si te quedas unos segundos: pasar de largo no te anuncia.</td>
    <td valign="top"><img src="docs/feed-light.png" alt="El tema claro"><br><b>A tu manera</b><br>11 temas, claros y oscuros, y 37 idiomas, también los que se leen de derecha a izquierda. Sigue solo el de tu sistema.</td>
  </tr>
</table>

Y además:

- **Reproductor flotante:** un video o un LIVE encima de todo mientras haces otra cosa.
- **Sonidos:** sus páginas, los que guardaste y la pestaña Música de los artistas, para escucharlos y descargarlos.
- **Protección para tu cuenta:** si tu conexión pasa a otro país, por una VPN por ejemplo, LinkTok se pone en pausa y pregunta antes de seguir. TikTok puede creer que robaron la cuenta y cerrar tu sesión en todas partes.
- **Vista previa de los enlaces** en los chats. Los perfiles, LIVE, videos y sonidos de TikTok tienen su propia tarjeta y se abren dentro de LinkTok.
- **Varias cuentas:** cambia de una a otra sin volver a iniciar sesión. Solo la abierta recibe mensajes y avisos.
- **Inicia sesión** con un código QR o con las cookies de tu navegador, en el formato que las tengas.
- **Hecho para el escritorio:** avisos, icono junto al reloj, atajos de teclado, `Ctrl+K` para ir a cualquier parte y un límite para el espacio que ocupa.

**Lo que falta:** notas de voz y llamadas (TikTok solo las permite desde su app del teléfono), subir videos, republicar, colecciones y listas, denunciar, votar en encuestas, comprar monedas, mandar regalos y macOS.

## Instalar

| Tu equipo | Archivo |
|---|---|
| **Windows** | [`LinkTok-Installer.exe`](https://github.com/Linkmail16/LinkTok/releases/latest). Pesa 1 MB: mira tu equipo y baja la versión que le toca |
| Windows, sin instalar | `LinkTok-…-windows-x64.zip`, `-x86.zip` si es de 32 bits o `-arm64.zip` |
| **Linux** de 64 bits | `LinkTok-…-linux-x64.tar.gz` |

Hace falta Windows 10 versión 1809 o posterior, o un Linux con glibc 2.35 o posterior (Ubuntu 22.04, Debian 12, Fedora 36). LinkTok se actualiza sola, y se puede apagar en Configuración.

<details>
<summary><b>Windows muestra la pantalla azul "Windows protegió su PC"</b></summary>

Los programas no llevan un certificado de pago, así que puede salir la primera vez. Si bajaste el archivo de esta página, elige *Más información* y luego *Ejecutar de todas formas*. Cada versión trae un `SHA256SUMS` por si quieres comprobarlo.
</details>

<details>
<summary><b>Captchas</b></summary>

Necesitan un componente web. En Windows es WebView2, de Microsoft, que ya traen Windows 11 y casi todos los Windows 10; si te falta, el instalador lo pone. En Linux es WebKitGTK, opcional: `libwebkit2gtk-4.1-0` en Debian y Ubuntu, `webkit2gtk4.1` en Fedora y `webkit2gtk-4.1` en Arch. Sin él, LinkTok usa Edge, Chrome, Chromium o Brave si tienes alguno.
</details>

<details>
<summary><b>Proxys</b></summary>

LinkTok usa el que esté puesto en Windows y se entera si lo cambias. En Linux, el de `HTTPS_PROXY` o `ALL_PROXY`. No admite scripts de proxy (PAC).
</details>

<details>
<summary><b>Qué está probado</b></summary>

La uso en Windows 11 de 64 bits y la pruebo en Ubuntu. La de 32 bits abre, pero se ha probado poco, y la de ARM64 compila, pero nadie la ha probado todavía. Cuéntame cómo te va.
</details>

## ¿Es segura mi cuenta?

No puedo prometer que no. Usar un cliente no oficial puede ir contra las condiciones de TikTok, y TikTok podría limitar o cerrar tu cuenta. Si perderla sería un problema serio, no uses LinkTok.

LinkTok solo hace lo que tú pulsas. Nunca automatizará me gusta, seguimientos ni mensajes, no infla visitas y no enseña contenido privado que no puedas ver ya.

Si TikTok pide un captcha, lo resuelves tú: dentro de LinkTok en Windows y en una ventana pequeña en Linux. Es el captcha de TikTok, y LinkTok nunca lo resuelve por ti.

## Privacidad

- No hay ningún servidor de LinkTok. La app habla con TikTok directamente, y con GitHub para buscar actualizaciones. Si falta WebView2 y decides instalarlo, se baja de Microsoft.
- Las vistas previas de los enlaces de los chats piden a esa página su título y su imagen, sin tus cookies. Si alguien te manda un enlace a una página poco conocida, no se pide nada hasta que pulses *Cargar vista previa*.
- A mí no me llega nada: ni estadísticas ni informes de errores.
- Tu sesión se guarda solo en tu equipo, cifrada con DPAPI en Windows o con una clave del llavero del sistema en Linux (sin llavero es un archivo sin cifrar que solo tu usuario puede leer). Al cerrarla se borra, junto con los mensajes guardados. Los mensajes y los ajustes no van cifrados.
- Igual que su web, LinkTok le dice a TikTok qué videos reproduces. Con eso se hace tu Para ti.

## Cómo lo medí

- Ryzen 5 4600G, Radeon RX 580, 32 GB de RAM y Windows 11. La tarjeta gráfica decodifica los videos.
- LinkTok: versión release, con la sesión iniciada. Edge: un perfil nuevo con una sola pestaña, sin extensiones y sin sesión.
- Una lectura cada pocos segundos durante 40 segundos, con un video en marcha. La "memoria privada" es la que muestra el Administrador de tareas. En Edge es la suma de todos sus procesos.
- El procesador es la parte de todo el equipo, contando los 12 hilos.
- No sonaban los mismos videos, y una sesión larga, un LIVE o un chat extenso usan más. La memoria reservada que no está en la RAM fue de unos 340 MB en LinkTok.
- En Linux necesita más: de 164 a 187 MB en el mismo feed, sin sesión, en Ubuntu.

Contando las páginas que comparte con otros programas, LinkTok usa entre 72 y 84 MB, y Edge entre 916 y 1013 MB.

## Compílalo tú

Hace falta [Rust](https://rustup.rs) 1.96 o más nuevo.

```sh
git clone https://github.com/Linkmail16/LinkTok
cd LinkTok
cargo run --release
```

En **Windows** hacen falta además las Build Tools de Visual Studio (C++ y el SDK de Windows), CMake, [NASM](https://nasm.us) y LLVM, con `LIBCLANG_PATH` apuntando a su carpeta `bin`.

En **Linux**, unos paquetes y un FFmpeg pequeño que prepara un script:

```sh
sudo apt install build-essential cmake ninja-build git pkg-config curl xz-utils nasm libclang-dev
bash tools/ffmpeg_linux.sh ~/ffmpeg
FFMPEG_DIR=~/ffmpeg cargo run --release
```

## Colaborar

Los avisos de fallos, las traducciones y los pull requests son bienvenidos: [CONTRIBUTING.md](CONTRIBUTING.md) explica cómo. Las traducciones están en [`i18n/`](i18n), un archivo por idioma, y casi ninguna la ha revisado un hablante nativo, así que si algo suena mal en el tuyo, avísame.

## Licencia

Software libre bajo la [GPL-3.0-or-later](LICENSE), menos el pequeño módulo que firma las peticiones, que [va ya compilado](crates/lk-net/FIRMADOR.md) para evitar problemas y alargar la vida del repositorio. Lleva dentro SQLite y BoringSSL (y en Linux un FFmpeg mínimo con licencia LGPL), y usa la fuente [TikTok Sans](https://github.com/tiktok/TikTokSans) (OFL 1.1). Las marcas, los videos, los stickers y los regalos son de sus dueños y esta licencia no los cubre. Las capturas usan personas inventadas y cuadros de películas libres de Blender ([créditos](docs/CREDITS.md)).

<p align="center"><sub>Hecho por <a href="https://github.com/Linkmail16">Linkmail</a>. Si te gusta LinkTok, una estrella ayuda a que más gente lo encuentre.</sub></p>
