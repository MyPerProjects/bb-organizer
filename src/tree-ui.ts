import {
  CalendarRange,
  ChevronRight,
  FileText,
  Folder,
  FolderInput,
  FolderPlus,
  Home,
  Pencil,
  RotateCcw,
  Trash2,
  Undo2,
  X,
  XCircle,
  createElement,
} from "lucide";
import type { TreeNode } from "./types";

export interface EditorCallbacks {
  onTreeChanged: (updatedRoot: TreeNode, remainingFiles: number) => void;
  onRestoreRequested: () => void;
}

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

export class TreeEditor {
  private root: TreeNode;
  private history: TreeNode[] = [];
  private selectedIds = new Set<string>();
  private collapsedIds = new Set<string>();
  private lastAnchorId: string | null = null;
  private editingNodeId: string | null = null;
  private container: HTMLElement;
  private callbacks: EditorCallbacks;
  private keydownHandler: (e: KeyboardEvent) => void;

  constructor(container: HTMLElement, root: TreeNode, callbacks: EditorCallbacks) {
    this.container = container;
    this.root = root;
    this.callbacks = callbacks;

    this.keydownHandler = (e: KeyboardEvent) => this.handleGlobalKeydown(e);
    window.addEventListener("keydown", this.keydownHandler);

    this.render();
  }

  public destroy(): void {
    window.removeEventListener("keydown", this.keydownHandler);
  }

  public setRoot(newRoot: TreeNode): void {
    this.root = newRoot;
    this.history = [];
    this.selectedIds.clear();
    this.collapsedIds.clear();
    this.lastAnchorId = null;
    this.editingNodeId = null;
    this.render();
    this.notifyChange();
  }

  public getRoot(): TreeNode {
    return this.root;
  }

  public countFiles(node: TreeNode = this.root): number {
    if (node.nodeType === "file") return 1;
    return node.children.reduce((acc, child) => acc + this.countFiles(child), 0);
  }

  private handleGlobalKeydown(e: KeyboardEvent): void {
    const activeTag = document.activeElement?.tagName.toLowerCase();
    if (activeTag === "input" || activeTag === "select" || activeTag === "textarea") return;
    if (document.querySelector("dialog[open]")) return;

    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
      if (this.history.length > 0) {
        e.preventDefault();
        this.undo();
      }
      return;
    }

    if (e.key === "Delete" && this.selectedIds.size > 0) {
      e.preventDefault();
      this.deleteItems(this.getEffectiveSelectedIds());
      return;
    }

    if (e.key === "Escape" && this.selectedIds.size > 0) {
      e.preventDefault();
      this.clearSelection();
    }
  }

  private cloneTree(node: TreeNode): TreeNode {
    return {
      ...node,
      children: node.children.map((c) => this.cloneTree(c)),
    };
  }

  private pushHistory(): void {
    this.history.push(this.cloneTree(this.root));
    if (this.history.length > 15) {
      this.history.shift();
    }
  }

  private undo(): void {
    const previous = this.history.pop();
    if (!previous) return;
    this.root = previous;
    this.selectedIds.clear();
    this.lastAnchorId = null;
    this.editingNodeId = null;
    this.render();
    this.notifyChange();
  }

  private notifyChange(): void {
    this.callbacks.onTreeChanged(this.root, this.countFiles(this.root));
  }

  private sanitizeName(raw: string): string {
    return raw
      .replace(/[<>:"/\\|?*\x00-\x1F]/g, "_")
      .replace(/^\.+/, "")
      .replace(/[. ]+$/, "")
      .trim();
  }

  private setSubtreeSelection(node: TreeNode, checked: boolean): void {
    if (node.id !== this.root.id) {
      if (checked) {
        this.selectedIds.add(node.id);
      } else {
        this.selectedIds.delete(node.id);
      }
    }
    for (const child of node.children) {
      this.setSubtreeSelection(child, checked);
    }
  }

  private unselectAncestorsOf(targetId: string, current: TreeNode = this.root): boolean {
    if (current.id === targetId) return true;

    for (const child of current.children) {
      if (this.unselectAncestorsOf(targetId, child)) {
        if (current.id !== this.root.id) {
          this.selectedIds.delete(current.id);
        }
        return true;
      }
    }
    return false;
  }

  private applyNodeToggle(node: TreeNode, checked: boolean): void {
    if (node.nodeType === "folder") {
      this.setSubtreeSelection(node, checked);
    } else if (checked) {
      this.selectedIds.add(node.id);
    } else {
      this.selectedIds.delete(node.id);
    }

    if (!checked) {
      this.unselectAncestorsOf(node.id);
    }
  }

  private getVisibleNodes(): TreeNode[] {
    const visible: TreeNode[] = [];
    const walk = (node: TreeNode): void => {
      if (node.id !== this.root.id) {
        visible.push(node);
      }
      if (node.nodeType === "folder" && !this.collapsedIds.has(node.id)) {
        for (const child of node.children) {
          walk(child);
        }
      }
    };
    walk(this.root);
    return visible;
  }

  private selectVisibleRange(fromId: string, toId: string, additive: boolean): void {
    const visible = this.getVisibleNodes();
    const idxA = visible.findIndex((n) => n.id === fromId);
    const idxB = visible.findIndex((n) => n.id === toId);

    if (idxA === -1 || idxB === -1) {
      this.applyNodeToggle(
        visible.find((n) => n.id === toId) ?? this.root,
        true
      );
      this.lastAnchorId = toId;
      return;
    }

    if (!additive) {
      this.selectedIds.clear();
    }

    const start = Math.min(idxA, idxB);
    const end = Math.max(idxA, idxB);
    for (let i = start; i <= end; i++) {
      this.applyNodeToggle(visible[i], true);
    }
  }

  private handleCheckboxInteraction(node: TreeNode, checked: boolean, shiftKey: boolean): void {
    if (shiftKey && this.lastAnchorId) {
      this.selectVisibleRange(this.lastAnchorId, node.id, true);
    } else {
      this.applyNodeToggle(node, checked);
      this.lastAnchorId = node.id;
    }
    this.syncSelectionUI();
  }

  private handleRowInteraction(
    node: TreeNode,
    isRoot: boolean,
    e: MouseEvent
  ): void {
    if (isRoot) return;

    if (e.shiftKey && this.lastAnchorId) {
      this.selectVisibleRange(this.lastAnchorId, node.id, e.ctrlKey || e.metaKey);
    } else if (e.ctrlKey || e.metaKey) {
      const nextState = !this.selectedIds.has(node.id);
      this.applyNodeToggle(node, nextState);
      this.lastAnchorId = node.id;
    } else {
      this.selectedIds.clear();
      this.applyNodeToggle(node, true);
      this.lastAnchorId = node.id;
    }
    this.syncSelectionUI();
  }

  private clearSelection(): void {
    this.selectedIds.clear();
    this.lastAnchorId = null;
    this.syncSelectionUI();
  }

  private hasAnySelectedDescendant(node: TreeNode): boolean {
    for (const child of node.children) {
      if (this.selectedIds.has(child.id) || this.hasAnySelectedDescendant(child)) {
        return true;
      }
    }
    return false;
  }

  private syncSelectionUI(): void {
    const rows = this.container.querySelectorAll<HTMLElement>(".editable-row[data-node-id]");
    rows.forEach((row) => {
      const id = row.dataset.nodeId!;
      const isSelected = this.selectedIds.has(id);
      row.classList.toggle("selected", isSelected);

      const cb = row.querySelector<HTMLInputElement>('input[type="checkbox"]');
      if (cb) {
        cb.checked = isSelected;
        const node = this.findNodeById(id);
        cb.indeterminate =
          !isSelected &&
          node !== null &&
          node.nodeType === "folder" &&
          this.hasAnySelectedDescendant(node);
      }
    });

    const effectiveCount = this.getEffectiveSelectedIds().length;
    const btnMove = this.container.querySelector<HTMLButtonElement>('[data-action="move"]');
    const btnDelete = this.container.querySelector<HTMLButtonElement>('[data-action="delete"]');
    const btnClear = this.container.querySelector<HTMLButtonElement>('[data-action="clear"]');

    if (btnMove) {
      btnMove.disabled = effectiveCount === 0;
      const labelNode = btnMove.lastChild;
      if (labelNode) labelNode.textContent = `Mover (${effectiveCount})`;
    }
    if (btnDelete) {
      btnDelete.disabled = effectiveCount === 0;
      const labelNode = btnDelete.lastChild;
      if (labelNode) labelNode.textContent = `Eliminar (${effectiveCount})`;
    }
    if (btnClear) {
      btnClear.style.display = this.selectedIds.size > 0 ? "inline-flex" : "none";
    }
  }

  private getEffectiveSelectedIds(): string[] {
    const effective: string[] = [];

    const walk = (node: TreeNode, ancestorSelected: boolean): void => {
      const isSelected = this.selectedIds.has(node.id);
      if (isSelected && !ancestorSelected) {
        effective.push(node.id);
      }
      for (const child of node.children) {
        walk(child, ancestorSelected || isSelected);
      }
    };

    for (const child of this.root.children) {
      walk(child, false);
    }
    return effective;
  }

  private findNodeById(id: string, current: TreeNode = this.root): TreeNode | null {
    if (current.id === id) return current;
    for (const child of current.children) {
      const found = this.findNodeById(id, child);
      if (found) return found;
    }
    return null;
  }

  private collectSubtreeIds(node: TreeNode, bucket: Set<string>): void {
    bucket.add(node.id);
    for (const child of node.children) {
      this.collectSubtreeIds(child, bucket);
    }
  }

  private detachNodes(idsToRemove: Set<string>, current: TreeNode = this.root): TreeNode[] {
    const detached: TreeNode[] = [];
    const kept: TreeNode[] = [];

    for (const child of current.children) {
      if (idsToRemove.has(child.id)) {
        detached.push(child);
      } else {
        detached.push(...this.detachNodes(idsToRemove, child));
        kept.push(child);
      }
    }

    current.children = kept;
    return detached;
  }

  private createFolderIn(parentFolder: TreeNode, name: string): TreeNode | null {
    const clean = this.sanitizeName(name);
    if (!clean) return null;

    this.pushHistory();
    const newFolder: TreeNode = {
      id: `custom_folder_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`,
      title: clean,
      fileName: null,
      nodeType: "folder",
      children: [],
    };

    parentFolder.children.unshift(newFolder);
    this.collapsedIds.delete(parentFolder.id);
    this.render();
    this.notifyChange();
    return newFolder;
  }

  private generateWeekFolders(): void {
    const existingNames = new Set(
      this.root.children
        .filter((n) => n.nodeType === "folder")
        .map((n) => n.title.toLowerCase())
    );

    let added = false;
    for (let i = 1; i <= 16; i++) {
      const label = `Semana ${String(i).padStart(2, "0")}`;
      if (!existingNames.has(label.toLowerCase())) {
        if (!added) {
          this.pushHistory();
          added = true;
        }
        this.root.children.push({
          id: `week_${i}_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
          title: label,
          fileName: null,
          nodeType: "folder",
          children: [],
        });
      }
    }

    if (added) {
      this.render();
      this.notifyChange();
    }
  }

  private moveItemsTo(itemIds: string[], targetFolderId: string): void {
    const targetFolder = this.findNodeById(targetFolderId);
    if (!targetFolder || targetFolder.nodeType !== "folder" || itemIds.length === 0) return;

    this.pushHistory();
    const idsSet = new Set(itemIds);
    const movedNodes = this.detachNodes(idsSet);
    targetFolder.children.push(...movedNodes);

    this.collapsedIds.delete(targetFolder.id);
    this.selectedIds.clear();
    this.lastAnchorId = null;
    this.render();
    this.notifyChange();
  }

  private deleteItems(itemIds: string[]): void {
    if (itemIds.length === 0) return;
    this.pushHistory();
    const idsSet = new Set(itemIds);
    this.detachNodes(idsSet);
    this.selectedIds.clear();
    this.lastAnchorId = null;
    this.render();
    this.notifyChange();
  }

  private renameNode(nodeId: string, newName: string): void {
    const clean = this.sanitizeName(newName);
    const node = this.findNodeById(nodeId);
    if (node && clean) {
      const currentName = node.nodeType === "file" && node.fileName ? node.fileName : node.title;
      if (currentName !== clean) {
        this.pushHistory();
        if (node.nodeType === "file") {
          node.fileName = clean;
          node.title = clean;
        } else {
          node.title = clean;
        }
      }
    }
    this.editingNodeId = null;
    this.render();
    this.notifyChange();
  }

  private createBaseDialog(
    titleText: string,
    subtitleText?: string,
    wide = false
  ): {
    dialog: HTMLDialogElement;
    body: HTMLDivElement;
    footer: HTMLDivElement;
    closeDialog: () => void;
  } {
    const dialog = document.createElement("dialog");
    dialog.className = wide ? "ux-modal modal-wide" : "ux-modal";

    const header = document.createElement("div");
    header.className = "ux-modal-header";

    const titleWrap = document.createElement("div");
    const h4 = document.createElement("h4");
    h4.textContent = titleText;
    titleWrap.appendChild(h4);

    if (subtitleText) {
      const sub = document.createElement("p");
      sub.className = "ux-modal-subtitle";
      sub.textContent = subtitleText;
      titleWrap.appendChild(sub);
    }

    const btnClose = document.createElement("button");
    btnClose.className = "ux-modal-close";
    btnClose.appendChild(makeIcon(X));
    btnClose.setAttribute("aria-label", "Cerrar ventana");

    header.append(titleWrap, btnClose);

    const body = document.createElement("div");
    body.className = "ux-modal-body";

    const footer = document.createElement("div");
    footer.className = "ux-modal-footer";

    dialog.append(header, body, footer);
    document.body.appendChild(dialog);

    const closeDialog = (): void => {
      if (dialog.open) dialog.close();
      dialog.remove();
    };

    btnClose.addEventListener("click", closeDialog);
    dialog.addEventListener("cancel", (e) => {
      e.preventDefault();
      closeDialog();
    });
    dialog.addEventListener("click", (e) => {
      if (e.target === dialog) closeDialog();
    });

    return { dialog, body, footer, closeDialog };
  }

  private openCreateFolderModal(): void {
    let targetParent = this.root;
    const effective = this.getEffectiveSelectedIds();
    if (effective.length === 1) {
      const candidate = this.findNodeById(effective[0]);
      if (candidate && candidate.nodeType === "folder") {
        targetParent = candidate;
      }
    }

    const { dialog, body, footer, closeDialog } = this.createBaseDialog(
      "Nueva carpeta",
      `Se creará dentro de: ${targetParent.title}`
    );

    const input = document.createElement("input");
    input.type = "text";
    input.className = "ux-modal-input";
    input.placeholder = "Ej. Sílabo, Semana 01, Evaluaciones...";
    body.appendChild(input);

    const btnCancel = document.createElement("button");
    btnCancel.textContent = "Cancelar";
    btnCancel.addEventListener("click", closeDialog);

    const btnCreate = document.createElement("button");
    btnCreate.className = "primary";
    btnCreate.textContent = "Crear carpeta";

    const submit = (): void => {
      if (!input.value.trim()) return;
      this.createFolderIn(targetParent, input.value);
      closeDialog();
    };

    btnCreate.addEventListener("click", submit);
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") submit();
    });

    footer.append(btnCancel, btnCreate);
    dialog.showModal();
    input.focus();
  }

  private openMoveModal(itemIds: string[]): void {
    if (itemIds.length === 0) return;

    const blockedIds = new Set<string>();
    for (const id of itemIds) {
      const node = this.findNodeById(id);
      if (node) this.collectSubtreeIds(node, blockedIds);
    }

    const subtitle =
      itemIds.length === 1
        ? `Elemento seleccionado: ${this.findNodeById(itemIds[0])?.title ?? "1 elemento"}`
        : `${itemIds.length} elementos seleccionados`;

    const { dialog, body, footer, closeDialog } = this.createBaseDialog(
      "Mover a carpeta...",
      subtitle,
      true
    );

    let chosenFolderId: string = this.root.id;

    const folderTreeBox = document.createElement("div");
    folderTreeBox.className = "folder-picker-tree";
    folderTreeBox.setAttribute("role", "listbox");

    const renderFolderChoices = (): void => {
      folderTreeBox.innerHTML = "";

      const walk = (node: TreeNode, depth: number): void => {
        if (node.nodeType !== "folder" || blockedIds.has(node.id)) return;

        const item = document.createElement("button");
        item.type = "button";
        item.className = "folder-picker-item";
        if (node.id === chosenFolderId) {
          item.classList.add("active");
        }
        item.style.paddingLeft = `${0.85 + depth * 1.25}rem`;

        const icon =
          node.id === this.root.id
            ? makeIcon(Home, "icon-folder")
            : makeIcon(Folder, "icon-folder");

        const name = document.createElement("span");
        name.textContent = node.id === this.root.id ? `${node.title} (Raíz del curso)` : node.title;

        item.append(icon, name);
        item.addEventListener("click", () => {
          chosenFolderId = node.id;
          renderFolderChoices();
        });
        item.addEventListener("dblclick", () => {
          this.moveItemsTo(itemIds, node.id);
          closeDialog();
        });

        folderTreeBox.appendChild(item);

        for (const child of node.children) {
          walk(child, depth + 1);
        }
      };

      walk(this.root, 0);
    };

    renderFolderChoices();
    body.appendChild(folderTreeBox);

    const quickCreateRow = document.createElement("div");
    quickCreateRow.className = "quick-subfolder-row";

    const quickInput = document.createElement("input");
    quickInput.type = "text";
    quickInput.className = "ux-modal-input";
    quickInput.placeholder = "Crear subcarpeta dentro de la carpeta elegida...";

    const btnQuickCreate = document.createElement("button");
    btnQuickCreate.type = "button";
    btnQuickCreate.className = "btn-with-icon";
    btnQuickCreate.append(makeIcon(FolderPlus), document.createTextNode("Crear"));

    const handleQuickCreate = (): void => {
      const parent = this.findNodeById(chosenFolderId) ?? this.root;
      const created = this.createFolderIn(parent, quickInput.value);
      if (created) {
        chosenFolderId = created.id;
        quickInput.value = "";
        renderFolderChoices();
      }
    };

    btnQuickCreate.addEventListener("click", handleQuickCreate);
    quickInput.addEventListener("keydown", (e) => {
      if (e.key === "Enter") handleQuickCreate();
    });

    quickCreateRow.append(quickInput, btnQuickCreate);
    body.appendChild(quickCreateRow);

    const btnCancel = document.createElement("button");
    btnCancel.textContent = "Cancelar";
    btnCancel.addEventListener("click", closeDialog);

    const btnConfirm = document.createElement("button");
    btnConfirm.className = "primary";
    btnConfirm.textContent = "Mover aquí";
    btnConfirm.addEventListener("click", () => {
      this.moveItemsTo(itemIds, chosenFolderId);
      closeDialog();
    });

    footer.append(btnCancel, btnConfirm);
    dialog.showModal();
  }

  private openRestoreConfirmModal(): void {
    const { dialog, body, footer, closeDialog } = this.createBaseDialog(
      "Restaurar estructura original",
      "Esta acción descartará los cambios de organización realizados."
    );

    const msg = document.createElement("p");
    msg.className = "ux-modal-text";
    msg.textContent =
      "El árbol volverá exactamente a como se encuentra publicado en Blackboard UPC. ¿Deseas continuar?";
    body.appendChild(msg);

    const btnCancel = document.createElement("button");
    btnCancel.textContent = "Cancelar";
    btnCancel.addEventListener("click", closeDialog);

    const btnConfirm = document.createElement("button");
    btnConfirm.className = "danger-solid";
    btnConfirm.textContent = "Sí, restaurar";
    btnConfirm.addEventListener("click", () => {
      closeDialog();
      this.callbacks.onRestoreRequested();
    });

    footer.append(btnCancel, btnConfirm);
    dialog.showModal();
  }

  private renderToolbar(): HTMLElement {
    const toolbar = document.createElement("div");
    toolbar.className = "editor-toolbar";

    const effectiveCount = this.getEffectiveSelectedIds().length;

    const btnNewFolder = document.createElement("button");
    btnNewFolder.className = "btn-with-icon";
    btnNewFolder.append(makeIcon(FolderPlus), document.createTextNode("Nueva carpeta"));
    btnNewFolder.title = "Crear una carpeta nueva";
    btnNewFolder.addEventListener("click", () => this.openCreateFolderModal());

    const btnWeeks = document.createElement("button");
    btnWeeks.className = "btn-with-icon";
    btnWeeks.append(makeIcon(CalendarRange), document.createTextNode("Semanas 01-16"));
    btnWeeks.title = "Generar carpetas Semana 01 a Semana 16";
    btnWeeks.addEventListener("click", () => this.generateWeekFolders());

    const btnMove = document.createElement("button");
    btnMove.dataset.action = "move";
    btnMove.className = "btn-with-icon";
    btnMove.append(makeIcon(FolderInput), document.createTextNode(`Mover (${effectiveCount})`));
    btnMove.disabled = effectiveCount === 0;
    btnMove.addEventListener("click", () => this.openMoveModal(this.getEffectiveSelectedIds()));

    const btnDelete = document.createElement("button");
    btnDelete.dataset.action = "delete";
    btnDelete.className = "btn-with-icon danger";
    btnDelete.append(makeIcon(Trash2), document.createTextNode(`Eliminar (${effectiveCount})`));
    btnDelete.disabled = effectiveCount === 0;
    btnDelete.addEventListener("click", () => this.deleteItems(this.getEffectiveSelectedIds()));

    const btnClear = document.createElement("button");
    btnClear.dataset.action = "clear";
    btnClear.className = "btn-with-icon btn-subtle";
    btnClear.append(makeIcon(XCircle), document.createTextNode("Limpiar"));
    btnClear.title = "Deseleccionar todo (Esc)";
    btnClear.style.display = this.selectedIds.size > 0 ? "inline-flex" : "none";
    btnClear.addEventListener("click", () => this.clearSelection());

    const btnUndo = document.createElement("button");
    btnUndo.className = "btn-with-icon";
    btnUndo.append(makeIcon(Undo2), document.createTextNode("Deshacer"));
    btnUndo.title = "Deshacer el último cambio (Ctrl+Z)";
    btnUndo.disabled = this.history.length === 0;
    btnUndo.addEventListener("click", () => this.undo());

    const btnRestore = document.createElement("button");
    btnRestore.className = "btn-with-icon";
    btnRestore.append(makeIcon(RotateCcw), document.createTextNode("Restaurar"));
    btnRestore.title = "Volver a la estructura original de Blackboard";
    btnRestore.addEventListener("click", () => this.openRestoreConfirmModal());

    toolbar.append(btnNewFolder, btnWeeks, btnMove, btnDelete, btnClear, btnUndo, btnRestore);
    return toolbar;
  }

  private renderNode(node: TreeNode, isRoot: boolean): HTMLElement {
    const wrapper = document.createElement("div");
    wrapper.className = isRoot ? "tree-node root-level" : "tree-node";

    const row = document.createElement("div");
    row.className = "node-row editable-row";
    row.dataset.nodeId = node.id;

    const isSelected = !isRoot && this.selectedIds.has(node.id);
    if (isSelected) {
      row.classList.add("selected");
    }

    let childrenWrap: HTMLDivElement | null = null;
    let chevronSvg: SVGElement | null = null;

    if (node.nodeType === "folder") {
      const toggle = document.createElement("button");
      toggle.className = "collapse-btn";
      const isCollapsed = this.collapsedIds.has(node.id);

      chevronSvg = makeIcon(ChevronRight, "icon-xs chevron-icon");
      if (!isCollapsed) {
        chevronSvg.classList.add("is-expanded");
      }

      toggle.appendChild(chevronSvg);
      toggle.setAttribute("aria-label", isCollapsed ? "Expandir carpeta" : "Contraer carpeta");
      toggle.addEventListener("click", (e) => {
        e.stopPropagation();
        const currentlyCollapsed = this.collapsedIds.has(node.id);
        if (currentlyCollapsed) {
          this.collapsedIds.delete(node.id);
          childrenWrap?.classList.remove("is-collapsed");
          chevronSvg?.classList.add("is-expanded");
          toggle.setAttribute("aria-label", "Contraer carpeta");
        } else {
          this.collapsedIds.add(node.id);
          childrenWrap?.classList.add("is-collapsed");
          chevronSvg?.classList.remove("is-expanded");
          toggle.setAttribute("aria-label", "Expandir carpeta");
        }
      });
      row.appendChild(toggle);
    } else {
      const spacer = document.createElement("span");
      spacer.className = "collapse-spacer";
      row.appendChild(spacer);
    }

    if (!isRoot) {
      const checkbox = document.createElement("input");
      checkbox.type = "checkbox";
      checkbox.checked = isSelected;
      if (!isSelected && node.nodeType === "folder" && this.hasAnySelectedDescendant(node)) {
        checkbox.indeterminate = true;
      }
      checkbox.setAttribute("aria-label", `Seleccionar ${node.title}`);
      checkbox.addEventListener("click", (e) => {
        e.stopPropagation();
        this.handleCheckboxInteraction(node, checkbox.checked, e.shiftKey);
      });
      row.appendChild(checkbox);
    }

    const icon =
      node.nodeType === "folder"
        ? makeIcon(Folder, "icon-folder")
        : makeIcon(FileText, "icon-file");
    row.appendChild(icon);

    const displayName =
      node.nodeType === "file" && node.fileName ? node.fileName : node.title;

    if (this.editingNodeId === node.id) {
      const input = document.createElement("input");
      input.type = "text";
      input.className = "rename-input";
      input.value = displayName;

      let committed = false;
      const commit = (): void => {
        if (committed) return;
        committed = true;
        this.renameNode(node.id, input.value);
      };

      input.addEventListener("click", (e) => e.stopPropagation());
      input.addEventListener("keydown", (e) => {
        if (e.key === "Enter") commit();
        if (e.key === "Escape") {
          committed = true;
          this.editingNodeId = null;
          this.render();
        }
      });
      input.addEventListener("blur", commit);

      row.appendChild(input);
      setTimeout(() => {
        input.focus();
        input.select();
      }, 0);
    } else {
      const label = document.createElement("span");
      label.className = node.nodeType === "folder" ? "node-folder" : "node-file";
      label.textContent = displayName;
      label.title = "Clic para seleccionar • Shift+Clic para rango • Doble clic para renombrar";
      label.addEventListener("dblclick", (e) => {
        e.stopPropagation();
        this.editingNodeId = node.id;
        this.render();
      });
      row.appendChild(label);

      row.addEventListener("click", (e) => this.handleRowInteraction(node, isRoot, e));

      const rowActions = document.createElement("div");
      rowActions.className = "row-actions";

      if (!isRoot) {
        const btnRowMove = document.createElement("button");
        btnRowMove.className = "icon-btn";
        btnRowMove.appendChild(makeIcon(FolderInput, "icon-sm"));
        btnRowMove.title = "Mover a otra carpeta";
        btnRowMove.addEventListener("click", (e) => {
          e.stopPropagation();
          const targets = this.selectedIds.has(node.id)
            ? this.getEffectiveSelectedIds()
            : [node.id];
          this.openMoveModal(targets);
        });
        rowActions.appendChild(btnRowMove);
      }

      const btnRename = document.createElement("button");
      btnRename.className = "icon-btn";
      btnRename.appendChild(makeIcon(Pencil, "icon-sm"));
      btnRename.title = "Renombrar";
      btnRename.addEventListener("click", (e) => {
        e.stopPropagation();
        this.editingNodeId = node.id;
        this.render();
      });
      rowActions.appendChild(btnRename);

      if (!isRoot) {
        const btnRowDelete = document.createElement("button");
        btnRowDelete.className = "icon-btn danger";
        btnRowDelete.appendChild(makeIcon(Trash2, "icon-sm"));
        btnRowDelete.title = "Eliminar";
        btnRowDelete.addEventListener("click", (e) => {
          e.stopPropagation();
          const targets = this.selectedIds.has(node.id)
            ? this.getEffectiveSelectedIds()
            : [node.id];
          this.deleteItems(targets);
        });
        rowActions.appendChild(btnRowDelete);
      }

      row.appendChild(rowActions);
    }

    wrapper.appendChild(row);

    if (node.nodeType === "folder") {
      childrenWrap = document.createElement("div");
      childrenWrap.className = "folder-children-wrap";
      if (this.collapsedIds.has(node.id)) {
        childrenWrap.classList.add("is-collapsed");
      }

      const childrenInner = document.createElement("div");
      childrenInner.className = "folder-children-inner";

      for (const child of node.children) {
        childrenInner.appendChild(this.renderNode(child, false));
      }

      childrenWrap.appendChild(childrenInner);
      wrapper.appendChild(childrenWrap);
    }

    return wrapper;
  }

  public render(): void {
    const prevScroll =
      this.container.querySelector<HTMLElement>(".editor-tree-area")?.scrollTop ?? 0;

    this.container.innerHTML = "";
    this.container.appendChild(this.renderToolbar());

    const treeScroll = document.createElement("div");
    treeScroll.className = "editor-tree-area";
    treeScroll.appendChild(this.renderNode(this.root, true));
    this.container.appendChild(treeScroll);

    treeScroll.scrollTop = prevScroll;
  }
}