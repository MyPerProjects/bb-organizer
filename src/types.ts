export interface CourseInfo {
  id: string;
  code: string;
  name: string;
  term: string;
}

export type NodeType = "folder" | "file";

export interface TreeNode {
  id: string;
  title: string;
  fileName: string | null;
  nodeType: NodeType;
  children: TreeNode[];
}

export interface ExternalLinkItem {
  title: string;
  url: string;
  folderPath: string;
}

export interface CourseScanResult {
  courseId: string;
  courseName: string;
  rootNodes: TreeNode[];
  externalLinks: ExternalLinkItem[];
  totalFiles: number;
}

export interface DownloadTask {
  fileId: string;
  folderSegments: string[];
  fileName: string;
}

export interface DownloadRequest {
  destinationDir: string;
  courseFolderName: string;
  folders: string[][];
  tasks: DownloadTask[];
  externalLinks: ExternalLinkItem[];
}

export interface DownloadProgress {
  current: number;
  total: number;
  fileName: string;
  status: "starting" | "ok" | "error" | "expired" | "cancelled" | "done" | string;
}

export interface DownloadErrorItem {
  fileName: string;
  targetPath: string;
  reason: string;
}

export interface DownloadSummary {
  downloaded: number;
  failed: number;
  cancelled: boolean;
  sessionExpired: boolean;
  courseDir: string;
  linksFileCreated: boolean;
  errors: DownloadErrorItem[];
}