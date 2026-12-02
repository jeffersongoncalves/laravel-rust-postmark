//! Postmark API client for Laravel for Rust: sending (single, template, batch), templates,
//! bounces, messages, outbound stats and suppressions.

use std::fmt;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::http::client::{self, PendingRequest};
use serde_json::{Map, Value, json};

/// Package config, read from `POSTMARK_*` env vars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostmarkConfig {
    /// `POSTMARK_API_URL`, default `https://api.postmarkapp.com`.
    pub api_url: String,
    /// Server token. `POSTMARK_TOKEN`.
    pub token: String,
    /// `POSTMARK_MESSAGE_STREAM`, default `outbound`.
    pub message_stream: String,
    /// Page size of list calls. `POSTMARK_DEFAULT_COUNT`, default 50.
    pub default_count: u32,
}

impl Default for PostmarkConfig {
    fn default() -> Self {
        Self {
            api_url: "https://api.postmarkapp.com".into(),
            token: String::new(),
            message_stream: "outbound".into(),
            default_count: 50,
        }
    }
}

/// A failed call.
#[derive(Debug)]
pub enum PostmarkError {
    /// A required argument is missing; nothing was sent.
    InvalidArgument(&'static str),
    /// Postmark refused the call. `code` is Postmark's `ErrorCode` (or the HTTP status),
    /// `body` the whole JSON body.
    Api {
        code: i64,
        message: String,
        body: Value,
    },
    Http(client::Error),
}

impl fmt::Display for PostmarkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(message) => f.write_str(message),
            Self::Api { message, .. } => f.write_str(message),
            Self::Http(error) => write!(f, "Postmark request failed: {error}"),
        }
    }
}

impl std::error::Error for PostmarkError {}

pub type Result<T> = std::result::Result<T, PostmarkError>;

/// A template, by numeric id or by alias.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template<'a> {
    Id(i64),
    Alias(&'a str),
}

impl From<i64> for Template<'_> {
    fn from(id: i64) -> Self {
        Self::Id(id)
    }
}

impl<'a> From<&'a str> for Template<'a> {
    fn from(alias: &'a str) -> Self {
        Self::Alias(alias)
    }
}

impl fmt::Display for Template<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id(id) => write!(f, "{id}"),
            Self::Alias(alias) => f.write_str(alias),
        }
    }
}

/// Query string pairs (filters).
pub type Query<'a> = &'a [(&'a str, String)];

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// Postmark API client.
#[derive(Debug, Clone, Default)]
pub struct Postmark {
    config: PostmarkConfig,
}

#[allow(clippy::missing_errors_doc)]
impl Postmark {
    #[must_use]
    pub fn new(config: PostmarkConfig) -> Self {
        Self { config }
    }

    fn http(&self) -> PendingRequest {
        PendingRequest::new()
            .base_url(self.config.api_url.trim_end_matches('/'))
            .accept_json()
            .header("X-Postmark-Server-Token", &self.config.token)
    }

    async fn send(request: PendingRequest) -> Result<Value> {
        let response = request.send().await.map_err(PostmarkError::Http)?;
        let body: Value = response.json().unwrap_or(Value::Null);
        if response.failed() {
            let status = response.status().as_u16();
            return Err(PostmarkError::Api {
                code: body["ErrorCode"].as_i64().unwrap_or(status.into()),
                message: body["Message"].as_str().map_or_else(
                    || format!("Postmark API error (HTTP {status})."),
                    str::to_owned,
                ),
                body,
            });
        }
        Ok(body)
    }

    pub async fn get(&self, path: &str, query: Query<'_>) -> Result<Value> {
        Self::send(self.http().get(path).query(query.to_vec())).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Result<Value> {
        Self::send(self.http().post(path).json(body)).await
    }

    pub async fn put(&self, path: &str, body: Value) -> Result<Value> {
        Self::send(self.http().put(path).json(body)).await
    }

    pub async fn delete(&self, path: &str) -> Result<Value> {
        Self::send(self.http().delete(path)).await
    }

    fn page<'a>(
        &self,
        count: Option<u32>,
        offset: u32,
        filters: Query<'a>,
    ) -> Vec<(&'a str, String)> {
        let mut query = vec![
            (
                "count",
                count.unwrap_or(self.config.default_count).to_string(),
            ),
            ("offset", offset.to_string()),
        ];
        query.extend(filters.iter().cloned());
        query
    }

    /// The server this token belongs to.
    pub async fn server(&self) -> Result<Value> {
        self.get("/server", &[]).await
    }

    /// Send one email. `to` is one address or several, comma separated. At least one of
    /// `html_body`/`text_body`. `options` (a JSON object) adds or overrides fields, such as
    /// `Cc`, `Tag`, `ReplyTo`, `Attachments` or `MessageStream`.
    pub async fn send_email(
        &self,
        from: &str,
        to: &[&str],
        subject: &str,
        html_body: Option<&str>,
        text_body: Option<&str>,
        options: Value,
    ) -> Result<Value> {
        if html_body.is_none() && text_body.is_none() {
            return Err(PostmarkError::InvalidArgument(
                "Either \"htmlBody\" or \"textBody\" is required.",
            ));
        }
        let mut payload = object(json!({
            "From": from,
            "To": to.join(","),
            "Subject": subject,
            "MessageStream": self.config.message_stream,
        }));
        if let Some(html) = html_body {
            payload.insert("HtmlBody".into(), html.into());
        }
        if let Some(text) = text_body {
            payload.insert("TextBody".into(), text.into());
        }
        payload.extend(object(options));
        self.post("/email", payload.into()).await
    }

    /// Send one email from a template (`TemplateId` or `TemplateAlias`).
    pub async fn send_email_with_template(
        &self,
        from: &str,
        to: &[&str],
        template: impl Into<Template<'_>>,
        model: Value,
        options: Value,
    ) -> Result<Value> {
        let model = if model.is_null() { json!({}) } else { model };
        let mut payload = object(json!({
            "From": from,
            "To": to.join(","),
            "TemplateModel": model,
            "MessageStream": self.config.message_stream,
        }));
        match template.into() {
            Template::Id(id) => payload.insert("TemplateId".into(), id.into()),
            Template::Alias(alias) => payload.insert("TemplateAlias".into(), alias.into()),
        };
        payload.extend(object(options));
        self.post("/email/withTemplate", payload.into()).await
    }

    fn with_stream(&self, messages: Vec<Value>) -> Result<Vec<Value>> {
        if messages.is_empty() {
            return Err(PostmarkError::InvalidArgument(
                "At least one message is required.",
            ));
        }
        Ok(messages
            .into_iter()
            .map(|message| {
                let mut payload = object(json!({ "MessageStream": self.config.message_stream }));
                payload.extend(object(message));
                payload.into()
            })
            .collect())
    }

    /// Up to 500 messages, each a `send_email`-style JSON object.
    pub async fn send_batch(&self, messages: Vec<Value>) -> Result<Value> {
        let messages = self.with_stream(messages)?;
        self.post("/email/batch", messages.into()).await
    }

    /// Up to 500 template messages, each a `send_email_with_template`-style JSON object.
    pub async fn send_batch_with_templates(&self, messages: Vec<Value>) -> Result<Value> {
        let messages = self.with_stream(messages)?;
        self.post("/email/batchWithTemplates", json!({ "Messages": messages }))
            .await
    }

    #[must_use]
    pub fn templates(&self) -> Templates<'_> {
        Templates(self)
    }

    #[must_use]
    pub fn bounces(&self) -> Bounces<'_> {
        Bounces(self)
    }

    #[must_use]
    pub fn messages(&self) -> Messages<'_> {
        Messages(self)
    }

    #[must_use]
    pub fn stats(&self) -> Stats<'_> {
        Stats(self)
    }

    #[must_use]
    pub fn suppressions(&self) -> Suppressions<'_> {
        Suppressions(self)
    }
}

/// `/templates`.
pub struct Templates<'a>(&'a Postmark);

#[allow(clippy::missing_errors_doc)]
impl Templates<'_> {
    /// `template_type` is `Standard`, `Layout` or `All`.
    pub async fn list(
        &self,
        count: Option<u32>,
        offset: u32,
        template_type: Option<&str>,
    ) -> Result<Value> {
        let mut query = vec![
            (
                "Count",
                count.unwrap_or(self.0.config.default_count).to_string(),
            ),
            ("Offset", offset.to_string()),
        ];
        query.extend(template_type.map(|t| ("TemplateType", t.to_owned())));
        self.0.get("/templates", &query).await
    }

    pub async fn get(&self, template: impl Into<Template<'_>>) -> Result<Value> {
        self.0
            .get(&format!("/templates/{}", template.into()), &[])
            .await
    }

    /// `attributes` (a JSON object) adds fields such as `HtmlBody`, `TextBody`, `Alias`.
    pub async fn create(&self, name: &str, subject: &str, attributes: Value) -> Result<Value> {
        if name.is_empty() {
            return Err(PostmarkError::InvalidArgument(
                "The \"name\" argument is required.",
            ));
        }
        let mut payload = object(json!({ "Name": name, "Subject": subject }));
        payload.extend(object(attributes));
        self.0.post("/templates", payload.into()).await
    }

    pub async fn update(
        &self,
        template: impl Into<Template<'_>>,
        attributes: Value,
    ) -> Result<Value> {
        self.0
            .put(&format!("/templates/{}", template.into()), attributes)
            .await
    }

    pub async fn delete(&self, template: impl Into<Template<'_>>) -> Result<Value> {
        self.0
            .delete(&format!("/templates/{}", template.into()))
            .await
    }
}

/// `/bounces`.
pub struct Bounces<'a>(&'a Postmark);

#[allow(clippy::missing_errors_doc)]
impl Bounces<'_> {
    /// `filters` such as `type`, `inactive`, `emailFilter`, `tag`, `fromdate`.
    pub async fn list(&self, filters: Query<'_>, count: Option<u32>, offset: u32) -> Result<Value> {
        let query = self.0.page(count, offset, filters);
        self.0.get("/bounces", &query).await
    }

    pub async fn get(&self, id: i64) -> Result<Value> {
        self.0.get(&format!("/bounces/{id}"), &[]).await
    }

    /// The raw source of the bounce.
    pub async fn dump(&self, id: i64) -> Result<Value> {
        self.0.get(&format!("/bounces/{id}/dump"), &[]).await
    }

    /// Reactivate the address so it can receive email again.
    pub async fn activate(&self, id: i64) -> Result<Value> {
        self.0
            .put(&format!("/bounces/{id}/activate"), json!({}))
            .await
    }

    pub async fn delivery_stats(&self) -> Result<Value> {
        self.0.get("/deliverystats", &[]).await
    }
}

/// `/messages`.
pub struct Messages<'a>(&'a Postmark);

#[allow(clippy::missing_errors_doc)]
impl Messages<'_> {
    /// `filters` such as `recipient`, `fromemail`, `tag`, `status`, `messagestream`.
    pub async fn outbound(
        &self,
        filters: Query<'_>,
        count: Option<u32>,
        offset: u32,
    ) -> Result<Value> {
        let query = self.0.page(count, offset, filters);
        self.0.get("/messages/outbound", &query).await
    }

    pub async fn inbound(
        &self,
        filters: Query<'_>,
        count: Option<u32>,
        offset: u32,
    ) -> Result<Value> {
        let query = self.0.page(count, offset, filters);
        self.0.get("/messages/inbound", &query).await
    }

    /// Details of an outbound message.
    pub async fn get(&self, id: &str) -> Result<Value> {
        self.0
            .get(&format!("/messages/outbound/{id}/details"), &[])
            .await
    }

    pub async fn inbound_details(&self, id: &str) -> Result<Value> {
        self.0
            .get(&format!("/messages/inbound/{id}/details"), &[])
            .await
    }
}

/// `/stats/outbound`. Every call takes an optional tag and `YYYY-MM-DD` dates.
pub struct Stats<'a>(&'a Postmark);

#[allow(clippy::missing_errors_doc)]
impl Stats<'_> {
    async fn query(
        &self,
        suffix: &str,
        tag: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Value> {
        let query: Vec<_> = [("tag", tag), ("fromdate", from), ("todate", to)]
            .into_iter()
            .filter_map(|(key, value)| value.map(|v| (key, v.to_owned())))
            .collect();
        self.0
            .get(&format!("/stats/outbound{suffix}"), &query)
            .await
    }

    pub async fn overview(
        &self,
        tag: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Value> {
        self.query("", tag, from, to).await
    }

    pub async fn sends(
        &self,
        tag: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Value> {
        self.query("/sends", tag, from, to).await
    }

    pub async fn bounces(
        &self,
        tag: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Value> {
        self.query("/bounces", tag, from, to).await
    }

    pub async fn opens(
        &self,
        tag: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Value> {
        self.query("/opens", tag, from, to).await
    }

    pub async fn clicks(
        &self,
        tag: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Value> {
        self.query("/clicks", tag, from, to).await
    }

    pub async fn spam(
        &self,
        tag: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Value> {
        self.query("/spam", tag, from, to).await
    }
}

/// `/message-streams/{stream}/suppressions`. `stream` defaults to `POSTMARK_MESSAGE_STREAM`.
pub struct Suppressions<'a>(&'a Postmark);

#[allow(clippy::missing_errors_doc)]
impl Suppressions<'_> {
    fn path(&self, stream: Option<&str>, suffix: &str) -> String {
        format!(
            "/message-streams/{}/suppressions{suffix}",
            stream.unwrap_or(&self.0.config.message_stream)
        )
    }

    fn payload(emails: &[&str]) -> Result<Value> {
        let emails: Vec<_> = emails
            .iter()
            .map(|email| email.trim())
            .filter(|email| !email.is_empty())
            .map(|email| json!({ "EmailAddress": email }))
            .collect();
        if emails.is_empty() {
            return Err(PostmarkError::InvalidArgument(
                "At least one email address is required.",
            ));
        }
        Ok(json!({ "Suppressions": emails }))
    }

    pub async fn list(&self, stream: Option<&str>) -> Result<Value> {
        self.0.get(&self.path(stream, "/dump"), &[]).await
    }

    pub async fn create(&self, emails: &[&str], stream: Option<&str>) -> Result<Value> {
        let body = Self::payload(emails)?;
        self.0.post(&self.path(stream, ""), body).await
    }

    pub async fn delete(&self, emails: &[&str], stream: Option<&str>) -> Result<Value> {
        let body = Self::payload(emails)?;
        self.0.post(&self.path(stream, "/delete"), body).await
    }
}

/// Reads `POSTMARK_*` env vars and registers a shared [`Postmark`].
pub struct PostmarkServiceProvider;

impl ServiceProvider for PostmarkServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        let defaults = PostmarkConfig::default();
        let filled = |key: &str| env.get::<String>(key).filter(|v| !v.is_empty());
        config.set(PostmarkConfig {
            api_url: filled("POSTMARK_API_URL").unwrap_or(defaults.api_url),
            token: filled("POSTMARK_TOKEN").unwrap_or_default(),
            message_stream: filled("POSTMARK_MESSAGE_STREAM").unwrap_or(defaults.message_stream),
            default_count: env
                .get::<u32>("POSTMARK_DEFAULT_COUNT")
                .unwrap_or(defaults.default_count),
        });
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<PostmarkConfig>().clone();
        app.instance(Postmark::new(config));
    }
}
