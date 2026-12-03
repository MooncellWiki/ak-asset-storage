use crate::external::secure_fs::SecureDir;
use axum::{
    Router,
    http::{
        Extensions, HeaderMap, HeaderValue, Response, StatusCode, Version, header::CONTENT_TYPE,
    },
    routing::{MethodRouter, get_service},
};
use std::{io, path::PathBuf, time::Duration};
use tower::ServiceBuilder;
use tower_http::{
    compression::{CompressionLayer, DefaultPredicate, Predicate},
    services::{ServeDir, fs::Backend},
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

pub fn serve_dir_with_charset(path: PathBuf) -> MethodRouter {
    secure_serve_dir(path, false)
}

pub fn serve_gamedata_dir_with_charset(path: PathBuf) -> MethodRouter {
    secure_serve_dir(path, true)
}

fn secure_serve_dir(path: PathBuf, allow_latest_alias: bool) -> MethodRouter {
    let header_layer = SetResponseHeaderLayer::overriding(CONTENT_TYPE, set_text_plain_charset);
    let backend = if allow_latest_alias {
        SecureBackend::with_latest_alias(path.clone())
    } else {
        SecureBackend::new(path.clone())
    };
    get_service(
        ServiceBuilder::new()
            .layer(header_layer)
            .service(ServeDir::with_backend(path, backend)),
    )
}

#[derive(Clone, Debug)]
struct SecureBackend {
    root: PathBuf,
    directory: SecureDir,
}

impl SecureBackend {
    fn new(root: PathBuf) -> Self {
        Self {
            directory: SecureDir::new(&root),
            root,
        }
    }

    fn with_latest_alias(root: PathBuf) -> Self {
        Self {
            directory: SecureDir::with_latest_alias(&root, "latest"),
            root,
        }
    }

    fn relative_path<'a>(&self, path: &'a std::path::Path) -> io::Result<&'a std::path::Path> {
        path.strip_prefix(&self.root).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "static asset path is outside its configured root",
            )
        })
    }
}

impl Backend for SecureBackend {
    type File = tokio::fs::File;
    type Metadata = std::fs::Metadata;
    type OpenFuture = std::future::Ready<io::Result<Self::File>>;
    type MetadataFuture = std::future::Ready<io::Result<Self::Metadata>>;

    fn open(&self, path: PathBuf) -> Self::OpenFuture {
        std::future::ready(
            self.relative_path(&path)
                .and_then(|relative| self.directory.open_file(relative))
                .map(tokio::fs::File::from_std)
                .map_err(|_| io::Error::from(io::ErrorKind::NotFound)),
        )
    }

    fn metadata(&self, path: PathBuf) -> Self::MetadataFuture {
        std::future::ready(
            self.relative_path(&path)
                .and_then(|relative| self.directory.metadata(relative))
                .map_err(|_| io::Error::from(io::ErrorKind::NotFound)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Uncompressed, apply_axum_middleware, serve_dir_with_charset,
        serve_gamedata_dir_with_charset,
    };
    use axum::{
        Extension, Router,
        body::{Body, to_bytes},
        http::{
            Request, StatusCode,
            header::{
                ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE,
                RANGE,
            },
        },
        routing::get,
    };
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

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn static_assets_reject_links_and_preserve_regular_ranges() {
        let temp = tempfile::tempdir().unwrap();
        let assets = temp.path().join("assets");
        std::fs::create_dir_all(assets.join("ordinary")).unwrap();
        std::fs::write(assets.join("ordinary/file.txt"), b"public bytes").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", assets.join("direct.txt")).unwrap();
        std::os::unix::fs::symlink("/etc", assets.join("intermediate")).unwrap();
        let router = Router::new().nest_service("/assets", serve_dir_with_charset(assets));

        let response = router
            .clone()
            .oneshot(
                Request::get("/assets/ordinary/file.txt")
                    .header(RANGE, "bytes=0-5")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[CONTENT_RANGE], "bytes 0-5/12");
        assert_eq!(
            response.headers()[CONTENT_TYPE],
            "text/plain; charset=utf-8"
        );
        assert_eq!(
            to_bytes(response.into_body(), 64).await.unwrap().as_ref(),
            b"public"
        );

        for path in ["/assets/direct.txt", "/assets/intermediate/passwd"] {
            let response = router
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn static_gamedata_allows_only_the_validated_latest_alias() {
        let temp = tempfile::tempdir().unwrap();
        let gamedata = temp.path().join("gamedata");
        std::fs::create_dir_all(gamedata.join("v1/excel")).unwrap();
        std::fs::write(gamedata.join("v1/excel/table.json"), b"{}").unwrap();
        std::os::unix::fs::symlink("./v1", gamedata.join("latest")).unwrap();
        let router = Router::new().nest_service(
            "/gamedata",
            serve_gamedata_dir_with_charset(gamedata.clone()),
        );

        let response = router
            .clone()
            .oneshot(
                Request::get("/gamedata/latest/excel/table.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            to_bytes(response.into_body(), 64).await.unwrap().as_ref(),
            b"{}"
        );

        std::fs::remove_file(gamedata.join("latest")).unwrap();
        std::os::unix::fs::symlink("/etc", gamedata.join("latest")).unwrap();
        let response = router
            .oneshot(
                Request::get("/gamedata/latest/passwd")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
