//! Coupons a service prints in loops, and one used under a row lock:
//! `tests/fixtures/coupon-rolls.json` holds Laravel's own answers to the fixture's
//! `CouponController`, and the rows each request leaves (coupon-rolls.php writes them), over the rows
//! of coupon-rolls-rows.json.

use serde_json::Value;

use crate::written_models::{app, wrong_answers};

/// The body with the random part of each code masked, as the recorder masks it.
fn masked(body: &str) -> String {
    let mut out: Vec<String> = body.split('"').map(str::to_owned).collect();
    let last = out.len() - 1;
    for part in &mut out[..last] {
        let at = part.len().saturating_sub(10);
        if part.len() >= 10
            && part.is_char_boundary(at)
            && part[at..].bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F'))
        {
            part.replace_range(at.., "<10>");
        }
    }
    out.join("\"")
}

#[laravel::test(app = app)]
async fn coupons_are_printed_and_used_as_php(app: laravel::Application) -> laravel::Result<()> {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/coupon-rolls.json")).unwrap();
    assert_eq!(cases.len(), 73);
    let setup = include_str!("../../fixtures/coupon-rolls-rows.json");
    let wrong = wrong_answers(&app, setup, &cases, |case, status, body, before, after| {
        // Text only strtotime() reads, a gift's number sent as text (the model a service gets
        // keeps it as text, and so does what an update's observer logs) and text a column would
        // change (`+1`): the request answers 501 and writes nothing. Any other number sent as text
        // is written as the number, and logged and answered as the text.
        let sent = case["sent"].as_str().unwrap();
        let date = sent.contains("tomorrow") || sent.contains("+1 day");
        let text = sent.contains("&gift_id=")
            || ["\"gift_id\":\"", "\"quantity\":\"", ":\"+"]
                .iter()
                .any(|k| sent.contains(k));
        if status == 501 && (date || case["status"] != 422 && text) {
            return after == before;
        }
        u64::from(status) == case["status"].as_u64().unwrap()
            && after == case["rows"].as_str().unwrap()
            && (status == 500 || masked(body) == case["body"].as_str().unwrap())
    })
    .await?;
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
