use laravel::Application;
use laravel::config::Env;
use laravel::http::client;
use laravel_rust_postmark::{Postmark, PostmarkConfig, PostmarkError};
use serde_json::{Value, json};

fn postmark() -> Postmark {
    Postmark::new(PostmarkConfig {
        token: "server-token".into(),
        ..PostmarkConfig::default()
    })
}

#[tokio::test]
async fn sends_and_manages() {
    Application::configure()
        .replace_env(Env::default())
        .create()
        .scope(async || {
            let http = client::fake().with("*", json!({ "ErrorCode": 0, "Message": "OK" }));
            let pm = postmark();
            pm.send_email(
                "a@x.test",
                &["b@x.test", "c@x.test"],
                "Hi",
                None,
                Some("Hello"),
                json!({ "Tag": "welcome" }),
            )
            .await
            .unwrap();
            pm.send_email_with_template(
                "a@x.test",
                &["b@x.test"],
                "welcome",
                json!({ "name": "T" }),
                json!(null),
            )
            .await
            .unwrap();
            pm.send_batch(vec![
                json!({ "From": "a@x.test", "MessageStream": "broadcast" }),
            ])
            .await
            .unwrap();
            pm.templates()
                .update(42, json!({ "Subject": "New" }))
                .await
                .unwrap();
            pm.bounces()
                .list(&[("type", "HardBounce".into())], None, 0)
                .await
                .unwrap();
            pm.suppressions()
                .create(&[" a@x.test ", ""], None)
                .await
                .unwrap();
            pm.stats().opens(Some("welcome"), None, None).await.unwrap();

            let sent = http.sent();
            assert_eq!(sent[0].url(), "https://api.postmarkapp.com/email");
            assert_eq!(
                sent[0].header("x-postmark-server-token"),
                Some("server-token")
            );
            let body: Value = sent[0].json().unwrap();
            assert_eq!(body["To"], "b@x.test,c@x.test");
            assert_eq!(body["MessageStream"], "outbound");
            assert_eq!(body["Tag"], "welcome");
            assert!(body.get("HtmlBody").is_none());

            let body: Value = sent[1].json().unwrap();
            assert_eq!(body["TemplateAlias"], "welcome");
            assert!(body.get("TemplateId").is_none());

            let body: Value = sent[2].json().unwrap();
            assert_eq!(
                body[0]["MessageStream"], "broadcast",
                "message overrides the stream"
            );

            assert_eq!(sent[3].method(), "PUT");
            assert!(sent[3].url().ends_with("/templates/42"));
            assert_eq!(
                sent[4].url(),
                "https://api.postmarkapp.com/bounces?count=50&offset=0&type=HardBounce"
            );
            assert!(
                sent[5]
                    .url()
                    .ends_with("/message-streams/outbound/suppressions")
            );
            let body: Value = sent[5].json().unwrap();
            assert_eq!(
                body,
                json!({ "Suppressions": [{ "EmailAddress": "a@x.test" }] })
            );
            assert_eq!(
                sent[6].url(),
                "https://api.postmarkapp.com/stats/outbound/opens?tag=welcome"
            );
        })
        .await;
}

#[tokio::test]
async fn errors() {
    Application::configure()
        .replace_env(Env::default())
        .create()
        .scope(async || {
            let _http = client::fake().with(
                "*",
                client::response()
                    .status(422)
                    .json(json!({ "ErrorCode": 300, "Message": "Invalid email request" })),
            );
            let pm = postmark();
            let Err(PostmarkError::Api { code, message, .. }) = pm.server().await else {
                panic!("expected an API error");
            };
            assert_eq!((code, message.as_str()), (300, "Invalid email request"));
            assert!(matches!(
                pm.send_email("a", &["b"], "s", None, None, json!(null))
                    .await,
                Err(PostmarkError::InvalidArgument(_))
            ));
            assert!(matches!(
                pm.send_batch(vec![]).await,
                Err(PostmarkError::InvalidArgument(_))
            ));
            assert!(matches!(
                pm.suppressions().delete(&[" "], None).await,
                Err(PostmarkError::InvalidArgument(_))
            ));
        })
        .await;
}
