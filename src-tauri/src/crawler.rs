use crate::models::{
    ContentListResponse, CourseInfo, CourseMembershipResponse, CourseScanResult,
    EmbeddedBbFile, ExternalLinkItem, NodeType, TreeNode,
};
use html_escape::decode_html_entities;
use reqwest::{cookie::Jar, Client, Url};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const BB_ORIGIN: &str = "https://aulavirtual.upc.edu.pe";

pub fn build_bb_client(
    raw_cookies: &[(String, String)],
) -> Result<(Client, Option<String>), String> {
    let jar = Arc::new(Jar::default());
    let base_url = Url::parse(BB_ORIGIN).map_err(|e| e.to_string())?;
    let mut xsrf_token = None;

    for (name, value) in raw_cookies {
        let cookie_str = format!(
            "{}={}; Domain=aulavirtual.upc.edu.pe; Path=/; Secure",
            name, value
        );
        jar.add_cookie_str(&cookie_str, &base_url);

        if name == "BbRouter" {
            for part in value.split(',') {
                if let Some(token) = part.strip_prefix("xsrf:") {
                    xsrf_token = Some(token.to_string());
                }
            }
        }
    }

    let client = Client::builder()
        .cookie_provider(jar)
        .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .build()
        .map_err(|e| format!("Error iniciando cliente HTTP: {}", e))?;

    Ok((client, xsrf_token))
}

pub struct BbCrawler {
    client: Client,
    xsrf_token: Option<String>,
}

struct ExtractedEmbedded {
    file_name: String,
    candidate_urls: Vec<String>,
}

impl BbCrawler {
    pub fn from_cookies(raw_cookies: &[(String, String)]) -> Result<Self, String> {
        let (client, xsrf_token) = build_bb_client(raw_cookies)?;
        Ok(Self { client, xsrf_token })
    }

    async fn get_json<T: serde::de::DeserializeOwned>(&self, path_or_url: &str) -> Result<T, String> {
        let full_url = if path_or_url.starts_with("http") {
            if !path_or_url.starts_with(BB_ORIGIN) {
                return Err("Bloqueado por seguridad: intento de consulta fuera de Blackboard UPC.".into());
            }
            path_or_url.to_string()
        } else {
            format!("{}{}", BB_ORIGIN, path_or_url)
        };

        let mut req = self.client.get(&full_url).header("Accept", "application/json");
        if let Some(ref xsrf) = self.xsrf_token {
            req = req.header("X-Blackboard-XSRF", xsrf);
        }

        let res = req
            .send()
            .await
            .map_err(|e| format!("Error de red al consultar Blackboard: {}", e))?;

        if res.status().as_u16() == 401 || res.status().as_u16() == 403 {
            return Err("La sesión de Blackboard expiró o no tiene permisos. Vuelve a iniciar sesión.".into());
        }

        if !res.status().is_success() {
            return Err(format!("Blackboard respondió con estado HTTP {}", res.status()));
        }

        res.json::<T>()
            .await
            .map_err(|e| format!("Error leyendo respuesta JSON de Blackboard: {}", e))
    }

    pub async fn fetch_active_courses(&self) -> Result<Vec<CourseInfo>, String> {
        let mut memberships = Vec::new();
        let mut visited_urls = HashSet::new();
        let mut next_url = Some(
            "/learn/api/public/v1/users/me/courses?expand=course&limit=100".to_string(),
        );

        while let Some(url) = next_url {
            if !visited_urls.insert(url.clone()) {
                break;
            }

            let page: CourseMembershipResponse = self.get_json(&url).await?;
            memberships.extend(page.results);

            next_url = page
                .paging
                .and_then(|p| p.next_page)
                .filter(|next| !next.trim().is_empty());
        }

        let mut courses: Vec<CourseInfo> = memberships
            .into_iter()
            .filter(|m| m.availability.as_ref().and_then(|a| a.available.as_deref()) == Some("Yes"))
            .filter_map(|m| {
                let detail = m.course?;
                let term = detail
                    .course_id
                    .split('-')
                    .nth(1)
                    .unwrap_or("Actual")
                    .to_string();

                Some(CourseInfo {
                    id: m.course_id,
                    code: detail.course_id,
                    name: detail.name,
                    term,
                })
            })
            .collect();

        courses.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(courses)
    }

    pub async fn scan_course(
        &self,
        course_id: &str,
        course_name: &str,
        url_registry: &mut HashMap<String, Vec<String>>,
    ) -> Result<CourseScanResult, String> {
        let mut external_links = Vec::new();
        let mut total_files = 0usize;

        let root_url = format!("/learn/api/v1/courses/{}/contents?limit=100", course_id);
        let root_nodes = self
            .crawl_level(
                course_id,
                &root_url,
                "",
                url_registry,
                &mut external_links,
                &mut total_files,
            )
            .await?;

        Ok(CourseScanResult {
            course_id: course_id.to_string(),
            course_name: course_name.to_string(),
            root_nodes,
            external_links,
            total_files,
        })
    }

    fn crawl_level<'a>(
        &'a self,
        course_id: &'a str,
        initial_url: &'a str,
        current_path: &'a str,
        url_registry: &'a mut HashMap<String, Vec<String>>,
        external_links: &'a mut Vec<ExternalLinkItem>,
        total_files: &'a mut usize,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<TreeNode>, String>> + Send + 'a>> {
        Box::pin(async move {
            let mut items = Vec::new();
            let mut visited_urls = HashSet::new();
            let mut next_url = Some(initial_url.to_string());

            while let Some(url) = next_url {
                if !visited_urls.insert(url.clone()) {
                    break;
                }

                let page: ContentListResponse = self.get_json(&url).await?;
                items.extend(page.results);

                next_url = page
                    .paging
                    .and_then(|p| p.next_page)
                    .filter(|next| !next.trim().is_empty());
            }

            let mut nodes = Vec::new();

            for item in items {
                match item.content_handler.as_str() {
                    "resource/x-bb-file" => {
                        if let Some((file_name, candidate_urls)) =
                            extract_direct_file(&item.content_detail)
                        {
                            url_registry.insert(item.id.clone(), candidate_urls);
                            *total_files += 1;

                            nodes.push(TreeNode {
                                id: item.id,
                                title: item.title,
                                file_name: Some(file_name),
                                node_type: NodeType::File,
                                children: Vec::new(),
                            });
                        }
                    }

                    "resource/x-bb-document" => {
                        let html_source = item.body.as_ref().and_then(|b| {
                            b.raw_text
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                                .or_else(|| {
                                    b.display_text.as_deref().filter(|s| !s.trim().is_empty())
                                })
                        });

                        if let Some(html) = html_source {
                            let embedded = extract_embedded_files(html);
                            for (idx, emb) in embedded.into_iter().enumerate() {
                                let virtual_id = format!("{}_emb_{}", item.id, idx);
                                url_registry.insert(virtual_id.clone(), emb.candidate_urls);
                                *total_files += 1;

                                nodes.push(TreeNode {
                                    id: virtual_id,
                                    title: emb.file_name.clone(),
                                    file_name: Some(emb.file_name),
                                    node_type: NodeType::File,
                                    children: Vec::new(),
                                });
                            }
                        }
                    }

                    "resource/x-bb-externallink" => {
                        if let Some(ext_url) = extract_external_url(&item.content_detail) {
                            external_links.push(ExternalLinkItem {
                                title: item.title,
                                url: ext_url,
                                folder_path: if current_path.is_empty() {
                                    "Raíz".to_string()
                                } else {
                                    current_path.to_string()
                                },
                            });
                        }
                    }

                    "resource/x-bb-folder" | "resource/x-bb-lesson" | "resource/x-bb-blankpage" => {
                        let next_path = if current_path.is_empty() {
                            item.title.clone()
                        } else {
                            format!("{}/{}", current_path, item.title)
                        };

                        let children_url = format!(
                            "/learn/api/v1/courses/{}/contents/{}/children?limit=100",
                            course_id, item.id
                        );

                        let children = self
                            .crawl_level(
                                course_id,
                                &children_url,
                                &next_path,
                                url_registry,
                                external_links,
                                total_files,
                            )
                            .await?;

                        if !children.is_empty() {
                            nodes.push(TreeNode {
                                id: item.id,
                                title: item.title,
                                file_name: None,
                                node_type: NodeType::Folder,
                                children,
                            });
                        }
                    }

                    _ => {}
                }
            }

            Ok(nodes)
        })
    }
}

fn normalize_bb_candidate(raw: &str, strip_query: bool) -> Option<String> {
    let decoded = decode_html_entities(raw).into_owned();
    let trimmed = decoded.trim();
    if trimmed.is_empty() {
        return None;
    }

    let full = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.starts_with('/') {
        format!("{}{}", BB_ORIGIN, trimmed)
    } else {
        format!("{}/{}", BB_ORIGIN, trimmed)
    };

    let mut parsed = Url::parse(&full).ok()?;
    let is_bb_origin = parsed.scheme() == "https"
        && parsed
            .host_str()
            .map(|h| h.eq_ignore_ascii_case("aulavirtual.upc.edu.pe"))
            .unwrap_or(false);

    if !is_bb_origin || parsed.path().starts_with("/sessions/") {
        return None;
    }

    parsed.set_fragment(None);
    if strip_query {
        parsed.set_query(None);
    }

    Some(parsed.into())
}

fn push_unique_candidate(list: &mut Vec<String>, candidate: Option<String>) {
    if let Some(url) = candidate {
        if !list.iter().any(|existing| existing == &url) {
            list.push(url);
        }
    }
}

fn extract_direct_file(detail: &Option<Value>) -> Option<(String, Vec<String>)> {
    let root = detail.as_ref()?.get("resource/x-bb-file")?;
    let file_obj = root.get("file").unwrap_or(root);

    let file_name = file_obj
        .get("fileName")
        .or_else(|| file_obj.get("linkName"))
        .and_then(|v| v.as_str())?
        .to_string();

    let mut candidates = Vec::new();
    if let Some(perm) = file_obj.get("permanentUrl").and_then(|v| v.as_str()) {
        push_unique_candidate(&mut candidates, normalize_bb_candidate(perm, false));
    }
    if let Some(res) = file_obj.get("resourceUrl").and_then(|v| v.as_str()) {
        push_unique_candidate(&mut candidates, normalize_bb_candidate(res, false));
    }

    if candidates.is_empty() {
        return None;
    }

    Some((file_name, candidates))
}

fn extract_external_url(detail: &Option<Value>) -> Option<String> {
    detail
        .as_ref()?
        .get("resource/x-bb-externallink")?
        .get("url")?
        .as_str()
        .map(|s| s.to_string())
}

fn extract_anchor_tags(html: &str) -> Vec<HashMap<String, String>> {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut tags = Vec::new();
    let mut i = 0;

    while i + 2 < len {
        if bytes[i] == b'<'
            && (bytes[i + 1] == b'a' || bytes[i + 1] == b'A')
            && (bytes[i + 2].is_ascii_whitespace() || bytes[i + 2] == b'>')
        {
            let mut j = i + 2;
            let mut quote: Option<u8> = None;

            while j < len {
                let b = bytes[j];
                if let Some(q) = quote {
                    if b == q {
                        quote = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'>' {
                    break;
                }
                j += 1;
            }

            if j >= len {
                break;
            }

            let attrs_slice = &html[i + 2..j];
            tags.push(parse_html_attributes(attrs_slice));
            i = j + 1;
        } else {
            i += 1;
        }
    }

    tags
}

fn parse_html_attributes(attrs_str: &str) -> HashMap<String, String> {
    let bytes = attrs_str.as_bytes();
    let len = bytes.len();
    let mut map = HashMap::new();
    let mut i = 0;

    while i < len {
        while i < len && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= len {
            break;
        }

        let name_start = i;
        while i < len
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let name = attrs_str[name_start..i].to_ascii_lowercase();

        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }

        let value = if i < len && bytes[i] == b'=' {
            i += 1;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }

            if i < len && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let val_start = i;
                while i < len && bytes[i] != q {
                    i += 1;
                }
                let raw_val = &attrs_str[val_start..i];
                if i < len {
                    i += 1;
                }
                decode_html_entities(raw_val).into_owned()
            } else {
                let val_start = i;
                while i < len && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                decode_html_entities(&attrs_str[val_start..i]).into_owned()
            }
        } else {
            String::new()
        };

        if !name.is_empty() {
            map.insert(name, value);
        }
    }

    map
}

fn extract_embedded_files(html: &str) -> Vec<ExtractedEmbedded> {
    let mut found = Vec::new();

    for attrs in extract_anchor_tags(html) {
        let bbtype = attrs
            .get("data-bbtype")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        if bbtype == "video" || bbtype == "embedded-unsafe-html" {
            continue;
        }

        let href = attrs.get("href").map(|s| s.as_str());

        if let Some(bbfile_json) = attrs.get("data-bbfile") {
            let Ok(parsed) = serde_json::from_str::<EmbeddedBbFile>(bbfile_json) else {
                continue;
            };

            if parsed.is_decorative == Some(true) {
                continue;
            }

            let file_name = parsed
                .display_name
                .or(parsed.file_name)
                .or(parsed.link_name)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());

            let Some(file_name) = file_name else {
                continue;
            };

            let mut candidates = Vec::new();
            if let Some(h) = href {
                push_unique_candidate(&mut candidates, normalize_bb_candidate(h, false));
            }
            if let Some(ref viewer) = parsed.viewer_url {
                push_unique_candidate(&mut candidates, normalize_bb_candidate(viewer, true));
            }
            if let Some(ref res) = parsed.resource_url {
                push_unique_candidate(&mut candidates, normalize_bb_candidate(res, false));
            }

            if !candidates.is_empty() {
                found.push(ExtractedEmbedded {
                    file_name,
                    candidate_urls: candidates,
                });
            }
        } else if let Some(h) = href {
            if let Some(normalized) = normalize_bb_candidate(h, false) {
                let lower = normalized.to_ascii_lowercase();
                if lower.contains("/bbcswebdav/")
                    && !lower.ends_with(".html")
                    && !lower.ends_with(".htm")
                {
                    let guessed_name = Url::parse(&normalized)
                        .ok()
                        .and_then(|u| {
                            u.path_segments()
                                .and_then(|mut s| s.next_back())
                                .map(|s| s.to_string())
                        })
                        .filter(|s| !s.is_empty() && !s.starts_with("xid-"))
                        .unwrap_or_else(|| format!("archivo_adjunto_{}.bin", found.len() + 1));

                    found.push(ExtractedEmbedded {
                        file_name: guessed_name,
                        candidate_urls: vec![normalized],
                    });
                }
            }
        }
    }

    found
}