//! Reading the plan's usage limits through Claude Code.
//!
//! A session's status line has the limits only after its first reply, so a
//! new session has nothing to say about them. Claude Code can be asked
//! without a session or a prompt: started with `--print` and stream-json
//! input, it answers a `get_usage` control request with what its `/usage`
//! screen shows, then exits. No model runs and nothing counts against the
//! plan. Claude Code makes the request itself with its own sign-in; the app
//! never sees the credentials.
//!
//! Checked with Claude Code 2.1.358:
//! - It keeps the answer for a minute (shared with `/usage`), so asking
//!   more often reads the same numbers.
//! - When it can't ask (its usage page limits requests), it gives its last
//!   numbers, up to an hour old, without the `model_scoped` field; without
//!   any, `rate_limits` is null.
//! - The Agent SDK calls this request experimental. When it changes, the
//!   reading fails and the status line's numbers still work.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use serde_json::Value;

use crate::claude_env::EnvMap;
use crate::process::{Cmd, run};
use crate::status::{LimitWindow, PlanReading};
use crate::time::parse_rfc3339_millis;

const TIMEOUT: Duration = Duration::from_secs(20);

/// `skip_behaviors`: leave out the scan of a week of transcripts.
const REQUEST: &str = concat!(
    r#"{"type":"control_request","request_id":"anveg-usage","request":{"subtype":"get_usage","skip_behaviors":true}}"#,
    "\n"
);

/// Ask Claude Code for the plan's limits. None: this sign-in has no plan
/// limits (an API key, say). Blocking: call on a background thread.
pub fn read_plan_usage(claude: &Path, env: &EnvMap, cwd: &Path) -> Result<Option<PlanReading>> {
    let cmd = Cmd::new(claude)
        .args(["--print", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
        // Nothing of the user's runs (hooks, plugins, MCP servers) and no
        // transcript is written.
        .args(["--safe-mode", "--strict-mcp-config", "--no-session-persistence", "--tools", ""])
        .cwd(cwd)
        .env(Some(env))
        .stdin(REQUEST)
        .timeout(TIMEOUT);
    let out = run(&cmd)?.check()?;
    parse_plan_usage(&out.stdout)
}

/// The limits in Claude Code's stream-json output.
fn parse_plan_usage(out: &[u8]) -> Result<Option<PlanReading>> {
    let text = String::from_utf8_lossy(out);
    let response = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|v| v["type"] == "control_response")
        .context("Claude Code did not answer the usage request")?;
    let response = &response["response"];
    if response["subtype"] != "success" {
        bail!("Claude Code could not read the usage: {}", response["error"].as_str().unwrap_or("no reason given"));
    }
    let usage = &response["response"];
    if usage["rate_limits_available"] == false {
        return Ok(None);
    }
    let limits = usage["rate_limits"]
        .as_object()
        .context("Claude Code has no usage numbers right now")?;
    let reading = PlanReading {
        five_hour: limits.get("five_hour").and_then(window),
        seven_day: limits.get("seven_day").and_then(window),
        fresh: limits.contains_key("model_scoped"),
    };
    if reading.five_hour.is_none() && reading.seven_day.is_none() {
        bail!("Claude Code's usage answer has neither limit");
    }
    Ok(Some(reading))
}

/// `{"utilization": 12, "resets_at": "2026-12-25T23:59:59.94+00:00"}`;
/// `resets_at` is null while nothing has been used since the last reset.
fn window(v: &Value) -> Option<LimitWindow> {
    let used = v["utilization"].as_f64().filter(|p| p.is_finite())?;
    let resets_at = match &v["resets_at"] {
        Value::Null => 0,
        at => (parse_rfc3339_millis(at.as_str()?)? + 500) / 1000,
    };
    Some(LimitWindow {
        used_percentage: used.clamp(0.0, 100.0).round() as u8,
        resets_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(available: bool, limits: &str) -> String {
        format!(
            concat!(
                r#"{{"type":"system","subtype":"ui_invalidate"}}"#,
                "\n",
                r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"u","response":"#,
                r#"{{"subscription_type":"max","rate_limits_available":{},"rate_limits":{},"behaviors":null}}}}}}"#,
                "\n"
            ),
            available, limits
        )
    }

    #[test]
    fn reads_both_limits() -> Result<()> {
        let out = answer(
            true,
            r#"{"five_hour":{"utilization":12,"resets_at":"2026-12-25T23:59:59.943648+00:00"},
                "seven_day":{"utilization":61.4,"resets_at":"2026-12-29T09:00:00.120000+00:00"},"model_scoped":[]}"#
                .replace('\n', "")
                .as_str(),
        );
        let got = parse_plan_usage(out.as_bytes())?;
        assert_eq!(
            got,
            Some(PlanReading {
                five_hour: Some(LimitWindow { used_percentage: 12, resets_at: 1_798_243_200 }),
                seven_day: Some(LimitWindow { used_percentage: 61, resets_at: 1_798_534_800 }),
                fresh: true,
            })
        );
        Ok(())
    }

    #[test]
    fn a_window_not_started_and_old_numbers() -> Result<()> {
        // No `model_scoped`: Claude Code's last numbers, not a new reading.
        let out = answer(true, r#"{"five_hour":{"utilization":0,"resets_at":null},"seven_day":null}"#);
        let got = parse_plan_usage(out.as_bytes())?.context("limits")?;
        assert_eq!(got.five_hour, Some(LimitWindow { used_percentage: 0, resets_at: 0 }));
        assert_eq!(got.seven_day, None);
        assert!(!got.fresh);
        Ok(())
    }

    #[test]
    fn no_plan_and_failures() -> Result<()> {
        assert_eq!(parse_plan_usage(answer(false, "null").as_bytes())?, None);
        assert!(parse_plan_usage(answer(true, "null").as_bytes()).is_err());
        assert!(parse_plan_usage(answer(true, "{}").as_bytes()).is_err());
        assert!(parse_plan_usage(b"").is_err());
        let refused = br#"{"type":"control_response","response":{"subtype":"error","error":"Unknown request"}}"#;
        assert!(parse_plan_usage(refused).is_err());
        Ok(())
    }
}
