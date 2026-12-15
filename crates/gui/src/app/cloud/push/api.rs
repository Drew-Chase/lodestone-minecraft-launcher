//! What the push needs from outside: the sync routes and the storage PUTs. [`Live`] is the real one; the tests use a
//! stand-in, so the push's rounds are tested without the network.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use lodestone_api::model::{BeginRequest, BeginUpload, BlobUpload, Committed, UploadSession, UploadUrls};
use lodestone_api::{Client, Error};

use crate::app::lodestone_account::tokens::BoxFuture;

/// Why a PUT to storage failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PutFailure {
    /// Storage refused the address, which is what an expired presigned PUT gets. Fresh addresses fix it.
    Refused,
    /// Anything else: the network, a file that changed size, or another status.
    Failed(String),
}

/// The upload a push begins: a version of the main line, a new request, or a new proposal for the open request it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Begin {
    Version(BeginUpload),
    Request(BeginRequest),
    Update(u64, BeginRequest),
}

/// The calls a push makes.
pub trait SyncApi: Send + Sync + 'static {
    fn begin(&self, token: String, cloud_id: u64, body: Begin) -> BoxFuture<Result<UploadSession, Error>>;
    fn fresh_urls(&self, token: String, cloud_id: u64, upload_id: String) -> BoxFuture<Result<UploadUrls, Error>>;
    fn commit(&self, token: String, cloud_id: u64, upload_id: String) -> BoxFuture<Result<Committed, Error>>;
    /// PUTs `file` to `upload`'s address, adding the bytes sent to `sent` as they go.
    fn put(&self, upload: BlobUpload, file: PathBuf, sent: Arc<AtomicU64>) -> BoxFuture<Result<(), PutFailure>>;
}

/// The Lodestone API and the shared HTTP client for storage.
pub struct Live {
    client: Client,
    http: reqwest::Client,
}

impl Live {
    pub fn new() -> Self {
        Self {
            client: Client::new(lodestone_api::default_base_url(), crate::app::lodestone_account::user_agent()),
            http: lodestone_net::client(),
        }
    }
}

impl Default for Live {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncApi for Live {
    fn begin(&self, token: String, cloud_id: u64, body: Begin) -> BoxFuture<Result<UploadSession, Error>> {
        let client = self.client.clone();
        Box::pin(async move {
            match body {
                Begin::Version(body) => client.begin_upload(&token, cloud_id, &body).await,
                Begin::Request(body) => client.begin_change_request(&token, cloud_id, &body).await,
                Begin::Update(request_id, body) => client.begin_request_update(&token, cloud_id, request_id, &body).await,
            }
        })
    }

    fn fresh_urls(&self, token: String, cloud_id: u64, upload_id: String) -> BoxFuture<Result<UploadUrls, Error>> {
        let client = self.client.clone();
        Box::pin(async move { client.refresh_upload_urls(&token, cloud_id, &upload_id).await })
    }

    fn commit(&self, token: String, cloud_id: u64, upload_id: String) -> BoxFuture<Result<Committed, Error>> {
        let client = self.client.clone();
        Box::pin(async move { client.commit(&token, cloud_id, &upload_id).await })
    }

    fn put(&self, upload: BlobUpload, file: PathBuf, sent: Arc<AtomicU64>) -> BoxFuture<Result<(), PutFailure>> {
        let http = self.http.clone();
        Box::pin(async move {
            let mut reported = 0;
            let result = lodestone_net::upload::put_file(&http, &upload.url, &upload.header_pairs(), &file, upload.size, |done| {
                sent.fetch_add(done.saturating_sub(reported), Ordering::Relaxed);
                reported = done;
            })
            .await;
            match result {
                Ok(()) => Ok(()),
                Err(lodestone_net::upload::Error::Status { status: 403, .. }) => Err(PutFailure::Refused),
                Err(error) => Err(PutFailure::Failed(error.to_string())),
            }
        })
    }
}
