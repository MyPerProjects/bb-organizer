import "./styles.css";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { TreeEditor } from "./tree-ui";
import type {
  CourseInfo,
  CourseScanResult,
  DownloadErrorItem,
  DownloadProgress,
  DownloadRequest,
  DownloadSummary,
  DownloadTask,
  TreeNode,
} from "./types";
import { Download, FileText, Folder, FolderOpen, Square, X, createElement } from "lucide";

let courses: CourseInfo[] = [];
let destinationDir: string | null = null;
let originalScan: CourseScanResult | null = null;
let editor: TreeEditor | null = null;
let currentFileCount = 0;
let isDownloading = false;
let hasCompletedDownload = false;

type LucideIconDef = Parameters<typeof createElement>[0];

function makeIcon(iconDef: LucideIconDef, extraClass = ""): SVGElement {
  const svg = createElement(iconDef);
  svg.classList.add("ui-icon");
  if (extraClass) {
    for (const cls of extraClass.split(/\s+/)) {
      if (cls) svg.classList.add(cls);
    }
  }
  return svg;
}

function cloneNodes(nodes: TreeNode[]): TreeNode[] {
  return nodes.map((node) => ({
    ...node,
    children: cloneNodes(node.children),
  }));
}

function sanitizeFolderName(name: string): string {
  return (
    name
      .replace(/[<>:"/\\|?*\x00-\x1F]/g, "_")
      .replace(/^\.+/, "")
      .replace(/[. ]+$/, "")
      .trim() || "Curso_Blackboard"
  );
}

function buildInitialModifiedRoot(scan: CourseScanResult): TreeNode {
  return {
    id: `root_${scan.courseId}`,
    title: sanitizeFolderName(scan.courseName),
    fileName: null,
    nodeType: "folder",
    children: cloneNodes(scan.rootNodes),
  };
}

function collectDownloadPlan(root: TreeNode): {
  courseFolderName: string;
  folders: string[][];
  tasks: DownloadTask[];
} {
  const folders: string[][] = [];
  const tasks: DownloadTask[] = [];

  const walk = (nodes: TreeNode[], prefix: string[]): void => {
    for (const node of nodes) {
      if (node.nodeType === "folder") {
        const nextSegments = [...prefix, node.title];
        folders.push(nextSegments);
        walk(node.children, nextSegments);
      } else {
        const fileName = node.fileName || node.title;
        tasks.push({
          fileId: node.id,
          folderSegments: [...prefix],
          fileName,
        });
      }
    }
  };

  walk(root.children, []);

  return {
    courseFolderName: root.title || "Curso_Blackboard",
    folders,
    tasks,
  };
}

function setControlsLocked(locked: boolean): void {
  const btnSync = document.getElementById("btn-sync") as HTMLButtonElement | null;
  const selectCourse = document.getElementById("select-course") as HTMLSelectElement | null;
  const btnScan = document.getElementById("btn-scan") as HTMLButtonElement | null;
  const btnFolder = document.getElementById("btn-folder") as HTMLButtonElement | null;
  const modContainer = document.getElementById("tree-modified");

  if (btnSync) btnSync.disabled = locked;
  if (selectCourse) selectCourse.disabled = locked || courses.length === 0;
  if (btnScan) btnScan.disabled = locked || courses.length === 0;
  if (btnFolder) btnFolder.disabled = locked;
  modContainer?.classList.toggle("is-locked", locked);
}

function updateDownloadButtonState(): void {
  const btnDownload = document.getElementById("btn-download") as HTMLButtonElement | null;
  const btnCancel = document.getElementById("btn-cancel-download") as HTMLButtonElement | null;
  const btnOpenFolder = document.getElementById("btn-open-folder") as HTMLButtonElement | null;
  if (!btnDownload) return;

  const linksCount = originalScan?.externalLinks.length ?? 0;

  btnDownload.innerHTML = "";
  if (isDownloading) {
    btnDownload.append(makeIcon(Download), document.createTextNode("Descargando..."));
    btnDownload.disabled = true;
  } else {
    const label =
      currentFileCount === 0 && linksCount > 0
        ? `Exportar ${linksCount} enlaces`
        : `Descargar ${currentFileCount} archivos`;
    btnDownload.append(makeIcon(Download), document.createTextNode(label));
    btnDownload.disabled = (currentFileCount === 0 && linksCount === 0) || destinationDir === null;
  }

  if (btnCancel) {
    btnCancel.style.display = isDownloading ? "inline-flex" : "none";
    if (!isDownloading) btnCancel.disabled = false;
  }

  if (btnOpenFolder) {
    btnOpenFolder.style.display = !isDownloading && hasCompletedDownload ? "inline-flex" : "none";
  }
}

function updateProgressUI(visible: boolean, current = 0, total = 0, label = ""): void {
  const progressBox = document.getElementById("download-progress-box");
  const linksInfo = document.getElementById("links-info");
  const fill = document.getElementById("download-progress-fill");
  const text = document.getElementById("download-progress-text");

  if (progressBox) progressBox.style.display = visible ? "flex" : "none";
  if (linksInfo) linksInfo.style.display = visible ? "none" : "inline";

  if (visible && fill && text) {
    const pct = total > 0 ? Math.min(100, Math.round((current / total) * 100)) : 100;
    fill.style.width = `${pct}%`;
    text.textContent = total > 0 ? `${current}/${total} (${pct}%) — ${label}` : label;
  }
}

function openErrorsModal(errors: DownloadErrorItem[]): void {
  const dialog = document.createElement("dialog");
  dialog.className = "ux-modal modal-wide";

  const header = document.createElement("div");
  header.className = "ux-modal-header";

  const titleWrap = document.createElement("div");
  const h4 = document.createElement("h4");
  h4.textContent = `Archivos con errores (${errors.length})`;
  const sub = document.createElement("p");
  sub.className = "ux-modal-subtitle";
  sub.textContent = "El resto del curso se guardó correctamente en tu carpeta destino.";
  titleWrap.append(h4, sub);

  const btnClose = document.createElement("button");
  btnClose.className = "ux-modal-close";
  btnClose.appendChild(makeIcon(X));
  btnClose.setAttribute("aria-label", "Cerrar ventana");

  header.append(titleWrap, btnClose);

  const body = document.createElement("div");
  body.className = "ux-modal-body";

  const list = document.createElement("div");
  list.className = "error-report-list";

  for (const err of errors) {
    const item = document.createElement("div");
    item.className = "error-report-item";

    const name = document.createElement("strong");
    name.textContent = err.targetPath || err.fileName;

    const reason = document.createElement("span");
    reason.textContent = err.reason;

    item.append(name, reason);
    list.appendChild(item);
  }

  body.appendChild(list);

  const footer = document.createElement("div");
  footer.className = "ux-modal-footer";

  const btnOk = document.createElement("button");
  btnOk.className = "primary";
  btnOk.textContent = "Entendido";
  footer.appendChild(btnOk);

  dialog.append(header, body, footer);
  document.body.appendChild(dialog);

  const closeDialog = (): void => {
    if (dialog.open) dialog.close();
    dialog.remove();
  };

  btnClose.addEventListener("click", closeDialog);
  btnOk.addEventListener("click", closeDialog);
  dialog.addEventListener("cancel", (e) => {
    e.preventDefault();
    closeDialog();
  });
  dialog.addEventListener("click", (e) => {
    if (e.target === dialog) closeDialog();
  });

  dialog.showModal();
}

function renderLayout(): void {
  document.body.innerHTML = `
    <header class="topbar">
      <div class="control-group">
        <button id="btn-login">1. Abrir Blackboard</button>
        <button id="btn-sync" class="primary">2. Cargar mis cursos</button>
      </div>

      <div class="control-group">
        <select id="select-course" disabled>
          <option value="">-- Inicia sesión para ver tus cursos --</option>
        </select>
        <button id="btn-scan" disabled>3. Escanear curso</button>
      </div>

      <div class="control-group">
        <button id="btn-folder">Elegir carpeta destino</button>
      </div>
    </header>

    <div class="status-bar">
      <span id="status-msg">Estado: Esperando inicio de sesión en Blackboard UPC.</span>
      <span id="dest-label">Destino: <strong>No seleccionado</strong></span>
    </div>

    <main class="workspace">
      <section class="panel">
        <div class="panel-header">
          <h3>Estructura Original (Blackboard)</h3>
          <span class="badge">Solo lectura</span>
        </div>
        <div id="tree-original" class="tree-container">
          <p class="empty-state">Selecciona un curso y pulsa "Escanear curso" para ver su contenido.</p>
        </div>
      </section>

      <section class="panel">
        <div class="panel-header">
          <h3>Estructura Modificada (Vista previa)</h3>
          <span class="badge editable" id="file-counter">0 archivos</span>
        </div>
        <div id="tree-modified" class="tree-container">
          <p class="empty-state">Aquí aparecerá la carpeta raíz del curso lista para organizar.</p>
        </div>
      </section>
    </main>

    <footer class="footer-bar">
      <div class="footer-left">
        <span id="links-info" class="links-info">
          Enlaces externos detectados: 0
        </span>
        <div id="download-progress-box" class="download-progress-box" style="display: none;">
          <div class="download-progress-track">
            <div id="download-progress-fill" class="download-progress-fill"></div>
          </div>
          <span id="download-progress-text" class="download-progress-text">Preparando...</span>
        </div>
      </div>

      <div class="footer-actions">
        <button id="btn-open-folder" class="btn-with-icon" style="display: none;"></button>
        <button id="btn-cancel-download" class="btn-with-icon danger" style="display: none;"></button>
        <button id="btn-download" class="primary btn-with-icon" disabled></button>
      </div>
    </footer>
  `;

  const btnOpenFolder = document.getElementById("btn-open-folder");
  if (btnOpenFolder) {
    btnOpenFolder.append(makeIcon(FolderOpen), document.createTextNode("Abrir carpeta"));
  }

  const btnCancel = document.getElementById("btn-cancel-download");
  if (btnCancel) {
    btnCancel.append(makeIcon(Square), document.createTextNode("Cancelar"));
  }

  updateDownloadButtonState();
  bindEvents();
}

function setStatus(text: string): void {
  const el = document.getElementById("status-msg");
  if (el) el.textContent = `Estado: ${text}`;
}

function renderReadOnlyTree(container: HTMLElement, nodes: TreeNode[], isRootLevel = true): void {
  for (const node of nodes) {
    const wrapper = document.createElement("div");
    wrapper.className = isRootLevel ? "tree-node root-level" : "tree-node";

    const row = document.createElement("div");
    row.className = "node-row";

    const icon = createElement(node.nodeType === "folder" ? Folder : FileText);
    icon.classList.add("ui-icon", node.nodeType === "folder" ? "icon-folder" : "icon-file");

    const label = document.createElement("span");
    label.className = node.nodeType === "folder" ? "node-folder" : "node-file";
    label.textContent = node.nodeType === "file" && node.fileName ? node.fileName : node.title;

    row.appendChild(icon);
    row.appendChild(label);

    if (node.nodeType === "file" && node.fileName && node.title !== node.fileName) {
      const sub = document.createElement("span");
      sub.className = "node-subname";
      sub.textContent = `(${node.title})`;
      row.appendChild(sub);
    }

    wrapper.appendChild(row);

    if (node.children.length > 0) {
      renderReadOnlyTree(wrapper, node.children, false);
    }

    container.appendChild(wrapper);
  }
}

function mountTrees(): void {
  const origContainer = document.getElementById("tree-original")!;
  const modContainer = document.getElementById("tree-modified")!;
  const counterEl = document.getElementById("file-counter")!;
  const linksEl = document.getElementById("links-info")!;

  if (editor) {
    editor.destroy();
    editor = null;
  }

  origContainer.innerHTML = "";
  modContainer.innerHTML = "";
  hasCompletedDownload = false;
  updateProgressUI(false);

  if (!originalScan) return;

  if (originalScan.rootNodes.length === 0) {
    origContainer.innerHTML =
      '<p class="empty-state">No se encontraron archivos descargables en este curso.</p>';
  } else {
    renderReadOnlyTree(origContainer, originalScan.rootNodes, true);
  }

  const initialModified = buildInitialModifiedRoot(originalScan);
  currentFileCount = originalScan.totalFiles;
  counterEl.textContent = `${currentFileCount} archivos`;
  linksEl.textContent = `Enlaces externos detectados: ${originalScan.externalLinks.length}`;

  editor = new TreeEditor(modContainer, initialModified, {
    onTreeChanged: (_updatedRoot, remainingFiles) => {
      currentFileCount = remainingFiles;
      counterEl.textContent = `${remainingFiles} archivos`;
      updateDownloadButtonState();
    },
    onRestoreRequested: () => {
      if (!originalScan || !editor) return;
      editor.setRoot(buildInitialModifiedRoot(originalScan));
      setStatus("Estructura restaurada al estado original de Blackboard.");
    },
  });

  updateDownloadButtonState();
}

async function startDownload(): Promise<void> {
  if (isDownloading || !editor || !originalScan || !destinationDir) return;

  const plan = collectDownloadPlan(editor.getRoot());
  if (plan.tasks.length === 0 && originalScan.externalLinks.length === 0) return;

  const request: DownloadRequest = {
    destinationDir,
    courseFolderName: plan.courseFolderName,
    folders: plan.folders,
    tasks: plan.tasks,
    externalLinks: originalScan.externalLinks,
  };

  isDownloading = true;
  hasCompletedDownload = false;
  setControlsLocked(true);
  updateDownloadButtonState();
  updateProgressUI(true, 0, plan.tasks.length, "Iniciando descarga...");
  setStatus(
    `Descargando ${plan.tasks.length} archivos en "${plan.courseFolderName}"...`
  );

  let unlisten: UnlistenFn | null = null;

  try {
    unlisten = await listen<DownloadProgress>("download-progress", (event) => {
      const p = event.payload;
      updateProgressUI(true, p.current, p.total, p.fileName);
    });

    const summary = await invoke<DownloadSummary>("descargar_curso", { request });
    hasCompletedDownload =
      summary.downloaded > 0 || summary.linksFileCreated || plan.folders.length > 0;

    if (summary.sessionExpired) {
      setStatus(
        `Sesión expirada (${summary.downloaded} descargados). Pulsa "1. Abrir Blackboard" y vuelve a conectar.`
      );
    } else if (summary.cancelled) {
      setStatus(
        `Descarga cancelada. Se guardaron ${summary.downloaded} archivos antes de detenerse.`
      );
    } else {
      const linksNote = summary.linksFileCreated ? " + _Enlaces_Externos.html" : "";
      const failNote = summary.failed > 0 ? ` (${summary.failed} con errores)` : "";
      setStatus(
        `Descarga completada: ${summary.downloaded} archivos guardados${linksNote}${failNote}.`
      );
    }

    if (summary.errors.length > 0) {
      openErrorsModal(summary.errors);
    }
  } catch (err) {
    setStatus(`Error durante la descarga: ${String(err)}`);
  } finally {
    if (unlisten) unlisten();
    isDownloading = false;
    setControlsLocked(false);
    updateProgressUI(false);
    updateDownloadButtonState();
  }
}

function bindEvents(): void {
  const btnLogin = document.getElementById("btn-login") as HTMLButtonElement;
  const btnSync = document.getElementById("btn-sync") as HTMLButtonElement;
  const selectCourse = document.getElementById("select-course") as HTMLSelectElement;
  const btnScan = document.getElementById("btn-scan") as HTMLButtonElement;
  const btnFolder = document.getElementById("btn-folder") as HTMLButtonElement;
  const btnDownload = document.getElementById("btn-download") as HTMLButtonElement;
  const btnCancel = document.getElementById("btn-cancel-download") as HTMLButtonElement;
  const btnOpenFolder = document.getElementById("btn-open-folder") as HTMLButtonElement;

  btnLogin.addEventListener("click", async () => {
    try {
      await invoke("abrir_blackboard");
      setStatus(
        "Ventana de Blackboard abierta. Inicia sesión y luego pulsa '2. Cargar mis cursos'."
      );
    } catch (err) {
      setStatus(`Error: ${String(err)}`);
    }
  });

  btnSync.addEventListener("click", async () => {
    btnSync.disabled = true;
    setStatus("Verificando sesión y obteniendo cursos activos...");
    try {
      courses = await invoke<CourseInfo[]>("verificar_sesion_y_listar_cursos");
      selectCourse.innerHTML = "";

      if (courses.length === 0) {
        const emptyOpt = document.createElement("option");
        emptyOpt.value = "";
        emptyOpt.textContent = "-- No se encontraron cursos activos --";
        selectCourse.appendChild(emptyOpt);
      } else {
        for (const c of courses) {
          const opt = document.createElement("option");
          opt.value = c.id;
          opt.textContent = `[${c.term}] ${c.name}`;
          selectCourse.appendChild(opt);
        }
      }

      selectCourse.disabled = courses.length === 0;
      btnScan.disabled = courses.length === 0;
      setStatus(`Sesión conectada. ${courses.length} cursos activos cargados.`);
    } catch (err) {
      setStatus(String(err));
    } finally {
      btnSync.disabled = false;
    }
  });

  btnScan.addEventListener("click", async () => {
    const selectedId = selectCourse.value;
    const course = courses.find((c) => c.id === selectedId);
    if (!course) return;

    btnScan.disabled = true;
    setStatus(`Escaneando estructura completa de "${course.name}"...`);
    try {
      originalScan = await invoke<CourseScanResult>("escanear_curso", {
        courseId: course.id,
        courseName: course.name,
      });

      mountTrees();
      setStatus(
        `Escaneo completado: ${originalScan.totalFiles} archivos y ${originalScan.externalLinks.length} enlaces externos encontrados.`
      );
    } catch (err) {
      setStatus(`Error al escanear: ${String(err)}`);
    } finally {
      btnScan.disabled = false;
    }
  });

  btnFolder.addEventListener("click", async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Selecciona la carpeta destino",
    });

    const path =
      typeof selected === "string"
        ? selected
        : Array.isArray(selected)
          ? selected[0]
          : null;

    if (path) {
      destinationDir = path;
      const destLabel = document.getElementById("dest-label");
      if (destLabel) {
        destLabel.innerHTML = "";
        destLabel.append("Destino: ");
        const strong = document.createElement("strong");
        strong.textContent = destinationDir;
        destLabel.appendChild(strong);
      }
      updateDownloadButtonState();
    }
  });

  btnDownload.addEventListener("click", () => {
    void startDownload();
  });

  btnCancel.addEventListener("click", async () => {
    btnCancel.disabled = true;
    setStatus("Cancelando descargas en curso...");
    try {
      await invoke("cancelar_descarga");
    } catch (err) {
      setStatus(`No se pudo cancelar: ${String(err)}`);
    }
  });

  btnOpenFolder.addEventListener("click", async () => {
    try {
      await invoke("abrir_carpeta_destino");
    } catch (err) {
      setStatus(`No se pudo abrir la carpeta: ${String(err)}`);
    }
  });
}

renderLayout();