use crate::external::secure_fs::{AssetMetadata, SecureDir};
use axum::{
    Router,
    http::{
        Extensions, HeaderMap, HeaderValue, Response, StatusCode, Version, header::CONTENT_TYPE,
    },
    routing::{MethodRouter, get_service},
};
use std::{
    future::Future,
    io,
    path::{Path, PathBuf},
    pin::Pin,
    task::{Context, Poll},
    time::{Duration, SystemTime},
};
use tokio::io::{AsyncRead, AsyncSeek, ReadBuf};
use tower::ServiceBuilder;
use tower_http::{
    compression::{CompressionLayer, DefaultPredicate, Predicate},
    services::{
        ServeDir,
        fs::{Backend, File as FsFile, Metadata as FsMetadata},
    },
    set_header::SetResponseHeaderLayer,
    timeout::RequestBodyTimeoutLayer,
};

/// Response extension that skips compression, for bodies that would not
/// shrink and should keep their `Content-Length` so browsers show progress.
#[derive(Clone, Copy, Debug)]
pub struct Uncompressed;

pub fn apply_axum_middleware(router: Router) -> Router {
    router
        .layer(RequestBodyTimeoutLayer::new(Duration::from_secs(10)))
        .layer(
            CompressionLayer::new().compress_when(DefaultPredicate::new().and(
                |_: StatusCode, _: Version, _: &HeaderMap, extensions: &Extensions| {
                    extensions.get::<Uncompressed>().is_none()
                },
            )),
        )
}

fn set_text_plain_charset<B>(response: &Response<B>) -> Option<HeaderValue> {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .filter(|content_type| content_type.starts_with("text/plain"))
        .map(|_| HeaderValue::from_static("text/plain; charset=utf-8"))
}

/// Serves `<asset_base_path>/<dir>` (`raw` or `gamedata`) as static files.
/// Links are followed only while they stay inside `asset_base_path` (see
/// [`SecureDir`]).
pub fn serve_asset_dir(asset_base_path: PathBuf, dir: &'static str) -> MethodRouter {
    let header_layer = SetResponseHeaderLayer::overriding(CONTENT_TYPE, set_text_plain_charset);
    let backend = SecureBackend {
        assets: SecureDir::new(asset_base_path),
        dir,
    };
    get_service(
        ServiceBuilder::new()
            .layer(header_layer)
            // The backend resolves paths below the asset root itself.
            .service(ServeDir::with_backend("", backend)),
    )
}

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Debug)]
struct SecureBackend {
    assets: SecureDir,
    dir: &'static str,
}

impl SecureBackend {
    /// Runs `lookup` off the async workers: it walks the path one component
    /// at a time, and the volume may be a network filesystem.
    fn lookup<T: Send + 'static>(
        &self,
        path: &Path,
        lookup: impl FnOnce(&SecureDir, &Path) -> io::Result<T> + Send + 'static,
    ) -> BoxFuture<'static, io::Result<T>> {
        let assets = self.assets.clone();
        // `ServeDir::with_backend` prefixes requested paths with its `.` base.
        let path = Path::new(self.dir).join(path.strip_prefix(".").unwrap_or(path));
        Box::pin(async move {
            tokio::task::spawn_blocking(move || lookup(&assets, &path))
                .await
                .map_err(io::Error::other)?
        })
    }
}

impl Backend for SecureBackend {
    type File = SecureFile;
    type Metadata = AssetMetadata;
    type OpenFuture = BoxFuture<'static, io::Result<SecureFile>>;
    type MetadataFuture = BoxFuture<'static, io::Result<AssetMetadata>>;

    // Errors pass through: `ServeDir` answers refusals (`PermissionDenied`,
    // `NotADirectory`, `InvalidInput`) and missing files with 404, and real
    // I/O failures with 500.
    fn open(&self, path: PathBuf) -> Self::OpenFuture {
        self.lookup(&path, |assets, path| {
            let file = assets.open_file(path)?;
            Ok(SecureFile(tokio::fs::File::from_std(file)))
        })
    }

    fn metadata(&self, path: PathBuf) -> Self::MetadataFuture {
        self.lookup(&path, SecureDir::metadata)
    }
}

/// A [`tokio::fs::File`] usable by `ServeDir`, whose own wrapper is private.
#[derive(Debug)]
struct SecureFile(tokio::fs::File);

impl AsyncRead for SecureFile {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncSeek for SecureFile {
    fn start_seek(mut self: Pin<&mut Self>, position: io::SeekFrom) -> io::Result<()> {
        Pin::new(&mut self.0).start_seek(position)
    }

    fn poll_complete(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<u64>> {
        Pin::new(&mut self.0).poll_complete(cx)
    }
}

impl FsFile for SecureFile {
    type Metadata = AssetMetadata;
    type MetadataFuture<'a> = BoxFuture<'a, io::Result<AssetMetadata>>;

    fn metadata(&self) -> Self::MetadataFuture<'_> {
        Box::pin(async move { AssetMetadata::from_std(&self.0.metadata().await?) })
    }
}

impl FsMetadata for AssetMetadata {
    fn is_dir(&self) -> bool {
        self.is_dir
    }

    fn modified(&self) -> io::Result<SystemTime> {
        Ok(self.modified)
    }

    fn len(&self) -> u64 {
        self.len
    }
}

#[cfg(test)]
mod tests {
    use super::{Uncompressed, apply_axum_middleware, serve_asset_dir};
    use axum::{
        Extension, Router,
        body::{Body, to_bytes},
        http::{
            Request, Response, StatusCode,
            header::{
                ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE,
                RANGE,
            },
        },
        routing::get,
    };
    use std::path::PathBuf;
    use tower::ServiceExt;

    #[tokio::test]
    async fn only_marked_responses_skip_compression() {
        let router = apply_axum_middleware(
            Router::new()
                .route(
                    "/marked",
                    get(|| async {
                        (
                            Extension(Uncompressed),
                            [(CONTENT_TYPE, "application/octet-stream")],
                            vec![0; 4096],
                        )
                    }),
                )
                // Served files with an unknown extension are octet-streams too.
                .route(
                    "/raw",
                    get(|| async { ([(CONTENT_TYPE, "application/octet-stream")], vec![0; 4096]) }),
                )
                .route("/text", get(|| async { "a".repeat(4096) })),
        );
        let fetch = |uri: &'static str| {
            let router = router.clone();
            async move {
                router
                    .oneshot(
                        Request::get(uri)
                            .header(ACCEPT_ENCODING, "gzip")
                            .body(Body::empty())
                            .expect("request"),
                    )
                    .await
                    .expect("response")
            }
        };
        let marked = fetch("/marked").await;
        assert!(!marked.headers().contains_key(CONTENT_ENCODING));
        assert_eq!(marked.headers()[CONTENT_LENGTH], "4096");
        assert_eq!(fetch("/raw").await.headers()[CONTENT_ENCODING], "gzip");
        assert_eq!(fetch("/text").await.headers()[CONTENT_ENCODING], "gzip");
    }

    async fn send(router: &Router, request: axum::http::request::Builder) -> Response<Body> {
        router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    async fn body(response: Response<Body>) -> Vec<u8> {
        to_bytes(response.into_body(), 1024).await.unwrap().to_vec()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn static_assets_serve_regular_files_from_a_relative_root() {
        use std::os::unix::fs::symlink;

        // The documented dev configuration uses a relative asset_base_path.
        let temp = tempfile::Builder::new()
            .prefix(".test-assets-")
            .tempdir_in(".")
            .unwrap();
        let base = PathBuf::from(temp.path().file_name().unwrap());
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(base.join("raw/ordinary")).unwrap();
        std::fs::create_dir_all(base.join("raw/audio_bank")).unwrap();
        std::fs::write(base.join("raw/ordinary/file.txt"), b"public bytes").unwrap();
        std::fs::write(outside.path().join("secret"), b"secret").unwrap();
        symlink(
            "../ordinary/file.txt",
            base.join("raw/audio_bank/shared.txt"),
        )
        .unwrap();
        symlink(outside.path().join("secret"), base.join("raw/direct.txt")).unwrap();
        symlink(outside.path(), base.join("raw/intermediate")).unwrap();
        let router = Router::new().nest_service("/assets", serve_asset_dir(base, "raw"));

        let response = send(
            &router,
            Request::get("/assets/ordinary/file.txt").header(RANGE, "bytes=0-5"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[CONTENT_RANGE], "bytes 0-5/12");
        assert_eq!(
            response.headers()[CONTENT_TYPE],
            "text/plain; charset=utf-8"
        );
        assert_eq!(body(response).await, b"public");

        let response = send(&router, Request::head("/assets/ordinary/file.txt")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CONTENT_LENGTH], "12");

        let response = send(&router, Request::get("/assets/ordinary")).await;
        assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);

        // Links that stay inside the asset tree are served.
        let response = send(&router, Request::get("/assets/audio_bank/shared.txt")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body(response).await, b"public bytes");

        for path in [
            "/assets/direct.txt",
            "/assets/intermediate/secret",
            "/assets/missing.txt",
        ] {
            let response = send(&router, Request::get(path)).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn static_gamedata_follows_the_latest_alias_only_inside_the_tree() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("assets");
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(base.join("gamedata/v1/excel")).unwrap();
        std::fs::create_dir_all(outside.join("excel")).unwrap();
        std::fs::write(base.join("gamedata/v1/excel/table.json"), b"{}").unwrap();
        std::fs::write(outside.join("excel/table.json"), b"secret").unwrap();
        symlink("./v1", base.join("gamedata/latest")).unwrap();
        let router =
            Router::new().nest_service("/gamedata", serve_asset_dir(base.clone(), "gamedata"));

        let response = send(&router, Request::get("/gamedata/latest/excel/table.json")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body(response).await, b"{}");

        std::fs::remove_file(base.join("gamedata/latest")).unwrap();
        symlink(&outside, base.join("gamedata/latest")).unwrap();
        let response = send(&router, Request::get("/gamedata/latest/excel/table.json")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
