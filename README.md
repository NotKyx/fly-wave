<div align="center">

<img src="assets/flywave.png" width="104" height="104" alt="Logo de Fly Wave">

# Fly Wave

**Un reproductor de Spotify rápido y nativo para Windows, con el DJ incluido.**

[![Descargar](https://img.shields.io/github/v/release/NotKyx/fly-wave?label=descargar&color=65ded5)](https://github.com/NotKyx/fly-wave/releases/latest)
[![Pruebas](https://github.com/NotKyx/fly-wave/actions/workflows/test.yml/badge.svg)](https://github.com/NotKyx/fly-wave/actions/workflows/test.yml)
![Windows 10 y 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4)
![Estado: en pruebas](https://img.shields.io/badge/estado-en%20pruebas-f5a623)

[**Descargar Fly Wave**](#descargar) · [Instalación](#instalación) · [Preguntas frecuentes](#preguntas-frecuentes) · [Reportar un problema](CONTRIBUTING.md) · [English](#english)

<img src="docs/img/inicio.webp" width="880" alt="Inicio de Fly Wave, con mezclas, artistas, la biblioteca a la izquierda y los controles abajo">

</div>

> [!IMPORTANT]
> **Fly Wave está en pruebas y mejora constante.** Necesita una cuenta **Spotify Premium**. Es independiente: no está afiliado a Spotify AB ni cuenta con su respaldo.

## Descargar

<div align="center">
<table>
<tr>
<td align="center" width="300">
<br>
<img src="docs/img/windows.svg" width="64" height="64" alt="">
<br><br>
<b>Windows</b>
<br>
<sub>10 y 11 · 64 bits · Instalador</sub>
<br><br>
<a href="https://github.com/NotKyx/fly-wave/releases/latest/download/FlyWave-Setup.exe"><img src="docs/img/descargar.svg" width="190" alt="Descargar Fly Wave para Windows"></a>
<br><br>
<a href="#instalación">Cómo se instala</a>
<br><br>
</td>
</tr>
</table>

<a href="https://github.com/NotKyx/fly-wave/releases/latest">Novedades y versión portable</a> · <a href="https://github.com/NotKyx/fly-wave/releases">Versiones anteriores</a>

</div>

## Tu cuenta y tus datos

- **El sonido es de Spotify:** lo pone Soloist, su reproductor oficial, que se descarga de sus propios servidores.
- **No vemos tu contraseña:** inicias sesión en la página de Spotify.
- **Nada pasa por nosotros:** la app habla directo con Spotify. No hay telemetría ni servidores de Fly Labs, y tu sesión queda cifrada en tu PC.
- **No descarga canciones:** solo reproduce, con tu propia cuenta Premium.
- **Puedes comprobarlo:** todo el código está en este repositorio y las actualizaciones van firmadas.

## Tu música, con mucha menos memoria

<div align="center">

<img src="docs/img/consumo.svg" width="880" alt="Memoria RAM en el mismo PC. Con música: Fly Wave 143 MB y Spotify 667 MB. Sin música: Fly Wave 122 MB y Spotify 678 MB">

</div>

| En el mismo PC | Fly Wave | App oficial de Spotify | Diferencia |
|---|---:|---:|---:|
| Memoria con música | **143 MB** | 667 MB | **78 % menos** |
| Memoria abierto, sin música | **122 MB** | 678 MB | **82 % menos** |
| Espacio en disco | **49 MB** | 460 MB | **89 % menos** |
| Procesos abiertos | **4** | 9 | |

Fly Wave está hecho en Rust y dibuja su propia ventana, sin un navegador dentro. Las cifras ya incluyen Soloist, el reproductor que pone el sonido.

<details>
<summary><b>Cómo lo medimos</b></summary>

- **Fecha y equipo:** 23 de diciembre de 2026, Windows 11 Pro, Intel Core i7-10700K y 32 GB de RAM.
- **Versiones:** Spotify 1.314.3042.0 de Microsoft Store. Fly Wave 0.2.0 con música y una compilación posterior sin música.
- **Condiciones:** las dos apps abiertas a la vez, con ventanas de 960 × 1032 a la vista. Es el promedio de entre 40 segundos y un minuto.
- **Memoria:** la privada de todos los procesos de cada app, la misma que muestra el Administrador de tareas. Con la memoria reservada, la diferencia con música baja al 62 % (351 MB frente a 927 MB).
- **Disco:** solo los programas, sin la música guardada en caché.
- **Procesador:** no lo comparamos, porque las dos usan muy poco y varía de un momento a otro.

En tu PC las cifras pueden cambiar.
</details>

## Qué puedes hacer

- **Escuchar tu Spotify** sin tener la app oficial instalada ni abierta en segundo plano.
- **Pedirle música al DJ** de Spotify, con la voz y el nombre que tenga en tu cuenta.
- **Ver todo sobre lo que suena:** toca la portada y se abre un panel con la letra, el artista, los créditos y lo que sigue, al lado de la página.
- **Ordenar tu biblioteca** y buscar dentro de cada lista.
- **Ordenar la cola** arrastrando canciones, quitar las que no quieras o vaciarla.
- **Armar tus listas más rápido:** elige varias canciones y arrástralas a la que quieras, o cámbialas de lugar.
- **Editar tus listas** en una sola ventana, con foto propia, y agregar una lista entera a otra.
- **Hacer una Fusión:** invita a un amigo con un enlace y Spotify les arma una lista con los gustos de los dos.
- **Ver tu perfil,** con tus artistas y canciones del mes, y cambiar tu nombre o tu foto.
- **Estar al día:** una campana reúne tus avisos de Spotify y la música nueva de los artistas que sigues, y la página de cada uno te dice qué canciones suyas te gustan.
- **Ver qué escuchan tus amigos** y escuchar a la vez que uno de ellos: entras por donde va su canción y lo sigues cuando cambia o pausa.
- **Abrir los enlaces de Spotify** que te manden, directo en Fly Wave.
- **Descubrir canciones con Smart Shuffle**, que suma recomendaciones de Spotify a tus listas y a Canciones que te gustan.
- **Controlar otros dispositivos** con Spotify Connect.
- **Ajustar el sonido** con el ecualizador y el Crossfade.
- **Elegir su aspecto:** tema Fly o Minimalista, con esquinas rectas, y colores originales u oscuros.
- **Olvidarte de abrirlo:** puede iniciar con Windows y quedarse en la bandeja.
- **Ahorrarte lo que Spotify deja de fondo:** mientras Fly Wave está abierto, cierra las partes de la app oficial que quedan sin ventana. No la toca si tiene una ventana abierta o está sonando, y se apaga en Ajustes.

## Así se ve

| Letra en pantalla completa | Panel del DJ |
|---|---|
| <img src="docs/img/letra.webp" alt="Letra sincronizada en pantalla completa, con la línea actual destacada"> | <img src="docs/img/dj.webp" alt="Panel del DJ con un pedido escrito y su respuesta"> |

| Listas | Cola |
|---|---|
| <img src="docs/img/lista.webp" alt="Una lista de reproducción con su portada y sus canciones"> | <img src="docs/img/cola.webp" alt="La cola de reproducción abierta sobre el inicio"> |

| Portada en grande | Asistente para conectar tu Spotify |
|---|---|
| <img src="docs/img/completa.webp" alt="La portada de la canción en grande sobre un fondo con sus colores"> | <img src="docs/img/asistente.webp" alt="El primer paso del asistente: crear y copiar la clave gratuita de Spotify"> |

<sub>Capturas de la app con canciones, artistas y portadas inventadas.</sub>

## Instalación

1. Pulsa el botón [**Descargar**](#descargar) y abre el archivo, que queda en tu carpeta **Descargas**.
2. Inicia sesión en la página de Spotify que se abre.
3. Un asistente te guía para activar **Soloist**, el reproductor oficial de Spotify: crea tu clave personal, pégala y espera la descarga. Se conecta solo: no necesitas el móvil ni la app de Spotify.

**Requisitos:** Windows 10 u 11 de 64 bits y Spotify Premium.

> [!NOTE]
> El instalador todavía no tiene firma digital de Windows, por lo que puede aparecer el aviso de SmartScreen. Descárgalo solo desde este repositorio; para continuar, elige **Más información** y luego **Ejecutar de todas formas**.

### Actualizaciones

- **Al encender el PC o abrir Fly Wave**, la versión nueva se instala sola. Tu sesión y tus ajustes se mantienen.
- **Si espera en la bandeja**, también se instala sola cuando no suena música.
- **Si tienes la ventana abierta**, aparece el botón **Actualización** junto a los botones de la ventana y tú eliges cuándo.
- Si hay música sonando, nunca se reinicia solo.
- Si GitHub no responde, en Ajustes aparece un botón para descargarla desde la web.

Puedes desactivar la instalación automática en **Ajustes → Actualizar automáticamente**. Solo admite actualizaciones firmadas por Fly Labs.

## Preguntas frecuentes

<details>
<summary><b>¿Por qué necesito una clave la primera vez?</b></summary>

Spotify no deja que muchos reproductores independientes suenen por su cuenta. Fly Wave usa Soloist, su reproductor oficial sin ventana, que pide una clave por persona. Solo se hace una vez.
</details>

<details>
<summary><b>El asistente me pide el móvil</b></summary>

Solo pasa si la conexión automática no funciona. Pon una canción en el Spotify del móvil y elige «Fly Wave» como dispositivo. El móvil y el PC deben estar en la misma wifi. Si usas una VPN, desactívala mientras vinculas. Si aparece «No disponible», pon una canción normal en el móvil, no el DJ, y vuelve a intentarlo.
</details>

<details>
<summary><b>Al abrirlo dice que falta <code>VCRUNTIME140.dll</code></b></summary>

Solo pasa hasta la versión 0.2.4: las siguientes ya lo llevan dentro. Lo más fácil es descargar la [última versión](https://github.com/NotKyx/fly-wave/releases/latest). Si aún te sale:

1. Descarga [Visual C++ Redistributable (x64)](https://aka.ms/vc14/vc_redist.x64.exe) de Microsoft.
2. Ábrelo y elige **Instalar**.
3. Reinicia el PC si lo pide y abre Fly Wave otra vez.

No descargues archivos `.dll` sueltos de otras páginas: pueden traer virus.
</details>

<details>
<summary><b>Falta <code>mfplat.dll</code> o no se ven los vídeos cortos de las canciones</b></summary>

Primero mira que **Video en Reproduciendo ahora** esté activado en Ajustes. Si lo está, puede que tu Windows sea una edición «N», que viene sin las piezas de vídeo. Lo ves en **Configuración → Sistema → Información**, en «Edición». Para añadirlas:

1. Abre **Configuración → Aplicaciones → Características opcionales**. En Windows 11 puede estar en **Sistema**.
2. Elige **Agregar una característica** o **Ver características**.
3. Busca **Media Feature Pack** (o «Paquete de características multimedia») e instálalo.
4. Reinicia el PC, aunque no lo pida.

Más detalles en la [página de Microsoft](https://support.microsoft.com/es-es/windows/experience/platform-variants/media-feature-pack-for-windows-n).
</details>

<details>
<summary><b>¿Descarga o exporta canciones?</b></summary>

No. Fly Wave solo reproduce, con tu propia cuenta Premium.
</details>

<details>
<summary><b>¿Por qué se cerró Spotify?</b></summary>

Mientras Fly Wave está abierto, cierra lo que la app oficial deja funcionando sin ventana, para que no gaste memoria. No la desinstala ni cambia sus ajustes, y puedes abrirla cuando quieras. Si cierras su ventana mientras descarga canciones, la descarga se corta. Para evitarlo, apaga **Ajustes → Cerrar Spotify en segundo plano**.
</details>

<details>
<summary><b>¿Dónde se guardan mis datos?</b></summary>

En tu PC, en `%LOCALAPPDATA%\flywave`. No hay telemetría ni servidores de Fly Labs. Se conecta a Spotify para la música y a GitHub para buscar versiones nuevas.
</details>

## English

**Fly Wave is a free, lightweight Spotify player for Windows, written in Rust.** It draws its own window, with no browser inside, and includes Spotify's DJ.

- **Less memory:** 143 MB while playing, against 667 MB for the official app on the same PC. [How we measured it](#tu-música-con-mucha-menos-memoria) (in Spanish).
- **Your account:** the sound comes from Soloist, Spotify's official player. You sign in on Spotify's own page, so Fly Wave never sees your password. No telemetry and no Fly Labs servers.
- **Your Spotify:** playlists, synced lyrics, the DJ and Spotify Connect, without the official app installed.
- **Your queue:** drag songs to reorder them, remove them or clear it all. Smart Shuffle adds Spotify's recommendations to your playlists and Liked Songs.
- **What's playing:** click the cover to open a panel beside the page with the lyrics, the artist, the credits and what comes next.
- **Your friends:** see what the people you follow are listening to, and listen along: you join at their place in the song and follow when they skip or pause. Start a Blend with a link, and Spotify makes a playlist from both of your tastes.
- **Your profile:** your top artists and songs of the month, and your name and photo to change.
- **Your playlists and artists:** choose several songs and drag them to a playlist, or to another place in it. Edit a playlist in one window, with a photo of your own. A bell gathers your Spotify notifications and new music by the artists you follow, and each artist's page shows which of their songs you like.
- **Your look:** the Fly theme or a minimalist one with straight corners, in the original or dark colors.
- **Your sound:** equalizer, Crossfade and a sleep timer that lowers the volume before stopping.
- **Less in the background:** while Fly Wave is open, it closes what the official Spotify app leaves running without a window. It stays if you use it, and you can turn this off in Settings.
- **In your language:** English, Spanish, German, Polish and Russian.

It needs **Spotify Premium** and 64-bit **Windows 10 or 11**. On first run, a guide helps you set up Soloist, Spotify's official player, which makes the sound. It is still in testing, so you may find bugs.

[**Download the installer**](https://github.com/NotKyx/fly-wave/releases/latest/download/FlyWave-Setup.exe) · [See it in action](https://flylabs.cl/en/fly-wave/)

Fly Wave only plays music; it does not download it. It is free and its code is public to read, but it is not open source. It is not affiliated with Spotify AB.

## Cómo se hizo

> [!NOTE]
> Este programa fue trabajado a detalle, combinando conocimientos de programación y *vibe coding* (desarrollo con ayuda de inteligencia artificial).

Fly Wave nació a partir del código de [Rustify](https://github.com/Davidonchik/rustify) y, hasta la versión 0.2.6, también reproducía con [librespot](https://github.com/librespot-org/librespot), ambos con licencia MIT. Gracias a sus autores. Hoy las canciones de Spotify suenan con Soloist, su reproductor oficial. La lista completa está en [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Licencia

Fly Wave es gratis. El código se puede leer, pero no es de código abierto: © 2026 Fly Labs, todos los derechos reservados. Los detalles están en [LICENSE](LICENSE).

Rustify y los demás componentes incluidos conservan sus propias licencias, listadas en [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Fly Wave no está afiliado a Spotify AB. Spotify es una marca de Spotify AB.

<div align="center">

Hecho por [Fly Labs](https://flylabs.cl)

</div>
