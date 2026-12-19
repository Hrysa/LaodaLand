use super::Admin;
use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{fs, io, path::PathBuf, sync::Arc};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Browse {
    path: Option<String>,
    device: Option<String>,
}

#[derive(Serialize)]
struct Directory {
    name: String,
    path: PathBuf,
}

#[derive(Serialize)]
struct Listing {
    path: PathBuf,
    parent: Option<PathBuf>,
    directories: Vec<Directory>,
}

fn list(path: Option<PathBuf>) -> io::Result<Listing> {
    let path = path.map_or_else(laoda_paths::home, Ok)?;
    if !path.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let path = path.canonicalize()?;
    if path.to_str().is_none() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut directories = Vec::new();
    for entry in fs::read_dir(&path)? {
        let entry = entry?;
        // List actual subdirectories, not files or links to other locations.
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if let Ok(name) = entry.file_name().into_string() {
                directories.push(Directory {
                    name,
                    path: entry.path(),
                });
            }
        }
    }
    directories.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(Listing {
        parent: path.parent().map(ToOwned::to_owned),
        path,
        directories,
    })
}

pub(super) async fn browse(State(admin): State<Arc<Admin>>, Json(query): Json<Browse>) -> Response {
    if let Some(device) = query.device {
        return match admin
            .agents
            .agents
            .directory(&device, query.path, false)
            .await
        {
            Ok(listing) => Json(listing).into_response(),
            Err(error) => (StatusCode::CONFLICT, Json(json!({"error":error}))).into_response(),
        };
    }
    let (status, message) = match tokio::task::spawn_blocking(move || {
        list(query.path.map(PathBuf::from))
    })
    .await
    {
        Ok(Ok(listing)) => return Json(listing).into_response(),
        Ok(Err(error)) => match error.kind() {
            io::ErrorKind::InvalidInput => (StatusCode::BAD_REQUEST, "请输入有效的服务器绝对路径"),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
                (StatusCode::NOT_FOUND, "目录不存在")
            }
            io::ErrorKind::PermissionDenied => (StatusCode::FORBIDDEN, "中枢没有读取此目录的权限"),
            _ => (StatusCode::INTERNAL_SERVER_ERROR, "无法读取目录"),
        },
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "无法读取目录"),
    };
    (status, Json(json!({"error": message}))).into_response()
}
