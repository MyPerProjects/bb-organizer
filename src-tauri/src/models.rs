use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseMembershipResponse {
    #[serde(default)]
    pub results: Vec<CourseMembership>,
    pub paging: Option<PagingInfo>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseMembership {
    pub course_id: String,
    pub availability: Option<Availability>,
    pub course: Option<CourseDetail>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    pub available: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseDetail {
    pub course_id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentListResponse {
    #[serde(default)]
    pub results: Vec<BbContentItem>,
    pub paging: Option<PagingInfo>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PagingInfo {
    pub next_page: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BbContentItem {
    pub id: String,
    pub title: String,
    pub content_handler: String,
    pub content_detail: Option<Value>,
    pub body: Option<BbBody>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BbBody {
    pub raw_text: Option<String>,
    pub display_text: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddedBbFile {
    pub link_name: Option<String>,
    pub display_name: Option<String>,
    pub file_name: Option<String>,
    pub resource_url: Option<String>,
    pub viewer_url: Option<String>,
    pub is_decorative: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseInfo {
    pub id: String,
    pub code: String,
    pub name: String,
    pub term: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum NodeType {
    Folder,
    File,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeNode {
    pub id: String,
    pub title: String,
    pub file_name: Option<String>,
    pub node_type: NodeType,
    pub children: Vec<TreeNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalLinkItem {
    pub title: String,
    pub url: String,
    pub folder_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseScanResult {
    pub course_id: String,
    pub course_name: String,
    pub root_nodes: Vec<TreeNode>,
    pub external_links: Vec<ExternalLinkItem>,
    pub total_files: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadTask {
    pub file_id: String,
    #[serde(default)]
    pub folder_segments: Vec<String>,
    pub file_name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRequest {
    pub destination_dir: String,
    pub course_folder_name: String,
    #[serde(default)]
    pub folders: Vec<Vec<String>>,
    #[serde(default)]
    pub tasks: Vec<DownloadTask>,
    #[serde(default)]
    pub external_links: Vec<ExternalLinkItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub current: usize,
    pub total: usize,
    pub file_name: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadErrorItem {
    pub file_name: String,
    pub target_path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadSummary {
    pub downloaded: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub session_expired: bool,
    pub course_dir: String,
    pub links_file_created: bool,
    pub errors: Vec<DownloadErrorItem>,
}