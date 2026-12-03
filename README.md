![Laravel Rust Postmark](banners/laravel-rust-postmark.png)

# Laravel Rust Postmark

[![Release](https://img.shields.io/github/v/release/jeffersongoncalves/laravel-rust-postmark?style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-postmark/releases)
[![Tests](https://img.shields.io/github/actions/workflow/status/jeffersongoncalves/laravel-rust-postmark/tests.yml?branch=main&label=tests&style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-postmark/actions/workflows/tests.yml)
[![License](https://img.shields.io/github/license/jeffersongoncalves/laravel-rust-postmark?style=flat-square)](LICENSE.md)

Postmark API client for [Laravel for Rust](https://laravel.com/rust). It covers:

- sending: single, from a template, and in batches;
- templates;
- bounces;
- outbound and inbound messages;
- outbound stats;
- suppressions.

Built on the framework's HTTP client — `laravel::http::client::fake()` works in your tests.

Rust port of [jeffersongoncalves/laravel-postmark](https://github.com/jeffersongoncalves/laravel-postmark).

> Laravel for Rust is in beta (0.x). This crate follows it and may break with it until 1.0.

## Installation

```toml
[dependencies]
laravel-rust-postmark = { git = "https://github.com/jeffersongoncalves/laravel-rust-postmark" }
```

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(laravel_rust_postmark::PostmarkServiceProvider);
    })
```

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `POSTMARK_TOKEN` | — | Server API token |
| `POSTMARK_MESSAGE_STREAM` | `outbound` | Stream used when a message doesn't name one |
| `POSTMARK_DEFAULT_COUNT` | `50` | Page size of list calls |
| `POSTMARK_API_URL` | `https://api.postmarkapp.com` | API base URL |

## Usage

```rust
use laravel::container::Inject;
use laravel_rust_postmark::{Postmark, PostmarkError};
use serde_json::json;

async fn example(postmark: Inject<Postmark>) -> Result<(), PostmarkError> {
    postmark.send_email(
        "hello@example.com", &["taylor@example.com"], "Welcome",
        Some("<p>Hi!</p>"), None,
        json!({ "Tag": "welcome" }), // any extra Postmark field
    ).await?;

    // Template by alias, or by numeric id: send_email_with_template(.., 123456, ..)
    postmark.send_email_with_template("hello@example.com", &["taylor@example.com"], "welcome", json!({ "name": "Taylor" }), json!(null)).await?;
    postmark.send_batch(vec![json!({ "From": "hello@example.com", "To": "a@example.com", "Subject": "Hi", "TextBody": "Hi" })]).await?;

    postmark.templates().list(None, 0, Some("Standard")).await?;
    postmark.bounces().list(&[("type", "HardBounce".into())], None, 0).await?;
    postmark.bounces().activate(692560173).await?;
    postmark.messages().outbound(&[("tag", "welcome".into())], Some(10), 0).await?;
    postmark.stats().opens(Some("welcome"), Some("2026-11-01"), None).await?;
    postmark.suppressions().create(&["bounced@example.com"], None).await?;
    Ok(())
}
```

Messages go to `POSTMARK_MESSAGE_STREAM` unless they set `MessageStream` themselves. Every call returns Postmark's JSON as `serde_json::Value`.

Errors:

- `InvalidArgument`: a required argument is missing (no body, an empty batch, no email address, an empty template name). Nothing is sent.
- `Api { code, message, body }`: Postmark refused the call. `code` is Postmark's `ErrorCode`, and `body` holds the whole JSON.
- `Http`: the request itself failed.

## Testing

```bash
cargo test
```

## License

The MIT License (MIT). See [LICENSE](LICENSE.md).
