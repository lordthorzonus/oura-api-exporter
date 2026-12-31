use chrono::{Days, Utc};
use ouraring_api_exporter::app::App;
use ouraring_api_exporter::poller::backfill::BackfillStatus;

use crate::common::{alice, config, connect, eventually, oura, sample};

#[tokio::test]
async fn backfills_in_30_day_chunks() {
    let oura = oura().await;
    let config = config(&oura, "");
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let from = Utc::now().date_naive() - Days::new(65);

    app.backfiller.start(&alice(), from).unwrap();
    eventually(async || {
        matches!(
            app.backfiller.status(&alice()),
            Some(BackfillStatus::Finished { .. })
        )
    })
    .await;

    // 65 days and part of today: two full chunks and one partial.
    let heart_rate_requests = oura
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.url.path() == "/v2/usercollection/heartrate")
        .count();
    assert_eq!(heart_rate_requests, 3);
    assert_eq!(
        sample(
            &app.metrics,
            r#"oura_exporter_backfill_chunks_total{person="alice",result="success"}"#
        )
        .as_deref(),
        Some("3")
    );
    assert_eq!(
        sample(
            &app.metrics,
            r#"oura_exporter_backfill_running{person="alice"}"#
        )
        .as_deref(),
        Some("0")
    );
}
