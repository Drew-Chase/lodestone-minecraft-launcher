//! The change request routes: proposals, the list and detail, comments, closing and the owner's merge.

use reqwest::Method;
use serde_json::json;

use super::{Client, segment};
use crate::error::Error;
use crate::model::{
    BeginRequest, ChangeRequest, Comment, Committed, Merged, RequestDetail, RequestStatus, Resolution, Review, ReviewState, UploadSession,
};

impl Client {
    /// Commits an upload and returns what it wrote: a version for an upload of the main line, a request for a proposal.
    pub async fn commit(&self, access_token: &str, instance_id: u64, upload_id: &str) -> Result<Committed, Error> {
        let path = format!("/instances/{instance_id}/uploads/{}/commit", segment(upload_id));
        self.json(self.request(Method::POST, &path, Some(access_token))).await
    }

    /// Begins the upload that opens a change request. PUT each blob, then [`Client::commit`].
    pub async fn begin_change_request(&self, access_token: &str, instance_id: u64, body: &BeginRequest) -> Result<UploadSession, Error> {
        let path = format!("/instances/{instance_id}/change-requests");
        self.json(self.request(Method::POST, &path, Some(access_token)).json(body)).await
    }

    /// Begins the upload that sends the open request `request_id` a new proposal. Only its author may.
    pub async fn begin_request_update(
        &self,
        access_token: &str,
        instance_id: u64,
        request_id: u64,
        body: &BeginRequest,
    ) -> Result<UploadSession, Error> {
        let path = format!("/instances/{instance_id}/change-requests/{request_id}/uploads");
        self.json(self.request(Method::POST, &path, Some(access_token)).json(body)).await
    }

    /// The instance's requests with `status`, newest first, at most 100. [`RequestStatus::Unknown`] lists them all.
    pub async fn change_requests(&self, access_token: &str, instance_id: u64, status: RequestStatus) -> Result<Vec<ChangeRequest>, Error> {
        #[derive(serde::Deserialize)]
        struct Answer {
            change_requests: Vec<ChangeRequest>,
        }
        let path = format!("/instances/{instance_id}/change-requests?status={}", status.as_str());
        let answer: Answer = self.json(self.request(Method::GET, &path, Some(access_token))).await?;
        Ok(answer.change_requests)
    }

    /// One request with its files, its diff and its comments.
    pub async fn change_request(&self, access_token: &str, instance_id: u64, request_id: u64) -> Result<RequestDetail, Error> {
        let path = format!("/instances/{instance_id}/change-requests/{request_id}");
        self.json(self.request(Method::GET, &path, Some(access_token))).await
    }

    /// Adds a comment to a request.
    pub async fn comment(&self, access_token: &str, instance_id: u64, request_id: u64, body: &str) -> Result<Comment, Error> {
        let path = format!("/instances/{instance_id}/change-requests/{request_id}/comments");
        let request = self.request(Method::POST, &path, Some(access_token)).json(&json!({ "body": body }));
        Ok(self.json::<CommentAnswer>(request).await?.comment)
    }

    /// Replaces the body of the caller's own comment.
    pub async fn edit_comment(&self, access_token: &str, instance_id: u64, request_id: u64, comment_id: u64, body: &str) -> Result<Comment, Error> {
        let path = format!("/instances/{instance_id}/change-requests/{request_id}/comments/{comment_id}");
        let request = self.request(Method::PATCH, &path, Some(access_token)).json(&json!({ "body": body }));
        Ok(self.json::<CommentAnswer>(request).await?.comment)
    }

    /// Deletes the caller's own comment, or any comment on an instance the caller owns.
    pub async fn delete_comment(&self, access_token: &str, instance_id: u64, request_id: u64, comment_id: u64) -> Result<(), Error> {
        let path = format!("/instances/{instance_id}/change-requests/{request_id}/comments/{comment_id}");
        self.empty(self.request(Method::DELETE, &path, Some(access_token))).await
    }

    /// Approves a request or asks for changes, with an optional note, replacing the caller's earlier review. An owner or
    /// editor other than the author may, while the request is open.
    pub async fn review_request(
        &self,
        access_token: &str,
        instance_id: u64,
        request_id: u64,
        state: ReviewState,
        body: Option<&str>,
    ) -> Result<Review, Error> {
        #[derive(serde::Deserialize)]
        struct Answer {
            review: Review,
        }
        let path = format!("/instances/{instance_id}/change-requests/{request_id}/reviews");
        let request = self
            .request(Method::POST, &path, Some(access_token))
            .json(&json!({ "state": state, "body": body }));
        Ok(self.json::<Answer>(request).await?.review)
    }

    /// Withdraws the caller's review of a request.
    pub async fn withdraw_review(&self, access_token: &str, instance_id: u64, request_id: u64) -> Result<(), Error> {
        let path = format!("/instances/{instance_id}/change-requests/{request_id}/reviews");
        self.empty(self.request(Method::DELETE, &path, Some(access_token))).await
    }

    /// Closes a request. The author or the owner may.
    pub async fn close_request(&self, access_token: &str, instance_id: u64, request_id: u64) -> Result<ChangeRequest, Error> {
        self.request_action(access_token, instance_id, request_id, "close").await
    }

    /// Opens a closed request again. The author or the owner may.
    pub async fn reopen_request(&self, access_token: &str, instance_id: u64, request_id: u64) -> Result<ChangeRequest, Error> {
        self.request_action(access_token, instance_id, request_id, "reopen").await
    }

    /// Merges a request into the main line. A conflict fails with `merge_conflict`, its paths and whether the game conflicts
    /// in [`Error::Api`]; send the owner's `resolution` to merge it anyway.
    pub async fn merge_request(
        &self,
        access_token: &str,
        instance_id: u64,
        request_id: u64,
        resolution: Option<&Resolution>,
    ) -> Result<Merged, Error> {
        let path = format!("/instances/{instance_id}/change-requests/{request_id}/merge");
        let mut request = self.request(Method::POST, &path, Some(access_token));
        if let Some(resolution) = resolution {
            request = request.json(&json!({ "resolve": resolution }));
        }
        self.json(request).await
    }

    async fn request_action(&self, access_token: &str, instance_id: u64, request_id: u64, action: &str) -> Result<ChangeRequest, Error> {
        #[derive(serde::Deserialize)]
        struct Answer {
            change_request: ChangeRequest,
        }
        let path = format!("/instances/{instance_id}/change-requests/{request_id}/{action}");
        let answer: Answer = self.json(self.request(Method::POST, &path, Some(access_token))).await?;
        Ok(answer.change_request)
    }
}

#[derive(serde::Deserialize)]
struct CommentAnswer {
    comment: Comment,
}
