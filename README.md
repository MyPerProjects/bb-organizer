# Organizador Blackboard UPC

Aplicación de escritorio multiplataforma (**Windows** y **Linux**) construida con **Tauri v2**, **Rust** y **TypeScript** para explorar, reorganizar y descargar de forma masiva los materiales de tus cursos activos en **Blackboard Learn Ultra (UPC)**.

---

## Características principales

- **Inicio de sesión integrado y seguro:** Abre Blackboard UPC dentro de una ventana aislada (modo incógnito en compilaciones de producción) compatible con inicio de sesión institucional y autenticación multifactor (MFA).
- **Escaneo profundo de cursos:** Detecta tanto archivos adjuntos directos (`resource/x-bb-file`) como documentos incrustados dentro de páginas de Blackboard Ultra (`resource/x-bb-document`), resolviendo automáticamente enlaces actualizados en cursos clonados de ciclos anteriores.
- **Vista previa y reorganización antes de descargar:**
  - Árbol interactivo de doble panel (estructura original vs. vista previa editable).
  - Creación de carpetas personalizadas y generación automática de estructura **Semana 01 a Semana 16**.
  - Selección múltiple (`Clic`, `Shift + Clic` para rangos y `Ctrl/Cmd + Clic`), movimiento por lotes, renombrado en línea, eliminación, historial de deshacer (`Ctrl + Z`) y restauración al árbol original.
- **Descarga concurrente por streaming:**
  - Hasta 4 descargas simultáneas con reintentos automáticos y respaldo entre URLs candidatas.
  - Validación de integridad (rechaza respuestas HTML falsas o archivos vacíos de 0 bytes).
  - Soporte nativo para rutas largas en Windows (`\\?\`) y sanitización automática de caracteres no válidos en nombres de carpetas y archivos.
- **Recopilación de enlaces externos:** Agrupa todos los enlaces externos del curso (sílabos, recursos web, videos, etc.) en un archivo local `_Enlaces_Externos.html` organizado por carpetas.

---

## Seguridad y privacidad

- **Sin almacenamiento de credenciales:** La aplicación nunca solicita ni guarda tu usuario o contraseña; la autenticación ocurre directamente en el portal oficial `aulavirtual.upc.edu.pe`.
- **Sesión exclusivamente en memoria RAM:** Las cookies de sesión se mantienen únicamente en la memoria del proceso Rust mientras la aplicación está abierta y nunca se escriben en disco ni se exponen al frontend.
- **Restricción de origen:** Todas las consultas y descargas están bloqueadas estrictamente al dominio institucional de Blackboard UPC.

---

## Requisitos para compilar desde el código fuente

### Windows 11
- [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (carga de trabajo *Desarrollo para el escritorio con C++*)
- [Rust (`rustup`)](https://www.rust-lang.org/tools/install)
- [Node.js LTS](https://nodejs.org/)
- WebView2 Runtime (incluido por defecto en Windows 11)

### Linux (Arch / CachyOS / Debian / Ubuntu / Fedora)
- **Rust (`rustup`)** y **Node.js LTS**
- Dependencias nativas de Tauri v2 (`webkit2gtk-4.1`, `gtk3`, `libayatana-appindicator`, `librsvg`, `openssl`, `pkg-config` y herramientas base de compilación).

---

## Instalación y ejecución en desarrollo

Clona el repositorio e instala las dependencias de Node.js:

    git clone https://github.com/MyPerProjects/bb-organizer.git
    cd bb-organizer
    npm install

Inicia la aplicación en modo desarrollo:

    npm run tauri dev

---

## Generar el instalador de producción

Compila el binario optimizado y genera el instalador correspondiente a tu sistema operativo:

    npm run tauri build

Los paquetes generados se guardan en:
- **Windows:** `src-tauri/target/release/bundle/nsis/` (`.exe`) y `src-tauri/target/release/bundle/msi/` (`.msi`).
- **Linux:** `src-tauri/target/release/bundle/deb/`, `rpm/` o `appimage/`.

---

## Flujo de uso

1. Pulsa **1. Abrir Blackboard** e inicia sesión con tu cuenta institucional UPC.
2. Pulsa **2. Cargar mis cursos** para sincronizar tus cursos activos.
3. Selecciona un curso en el desplegable y pulsa **3. Escanear curso**.
4. *(Opcional)* Reorganiza, renombra o filtra carpetas y archivos en el panel derecho.
5. Elige una carpeta de destino con **Elegir carpeta destino** y pulsa **Descargar archivos**.

---

## Aviso legal

Este proyecto es una herramienta independiente desarrollada con fines exclusivamente educativos y de organización académica personal. No está afiliado, respaldado ni mantenido por la Universidad Peruana de Ciencias Aplicadas (UPC) ni por Anthology / Blackboard.