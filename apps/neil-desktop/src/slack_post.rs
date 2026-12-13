//! The window's side of "Post to Slack thread" (docs/SLACK_THREADS.md). Neil holds no Slack
//! token: the post is made by the user's own `claude -p` through its Slack connector, with
//! that one write tool allowed and nothing else (see `neil_bridge::ClaudeSlack`).
use async_trait::async_trait;
use neil_bridge::{
    ClaudeSlack, Posted, SlackPostError, SlackRun, ThreadPost, post_root_with_thread, retry_thread,
};
use neil_runner::Redactor;
use neil_subscribe::connector::{ClaudeRun, ProcessClaude};
use neil_ui::slack_thread::SlackOutcome;
use std::sync::Arc;
use std::time::Duration;

const RUN_TIMEOUT: Duration = Duration::from_secs(120);
const MODEL: &str = "haiku";
const BUDGET_USD: f64 = 0.10;

struct Run {
    bin: String,
    claude: ProcessClaude,
}

#[async_trait]
impl SlackRun for Run {
    async fn run(&self, argv: &[String]) -> Result<String, String> {
        self.claude.run(&self.bin, argv, RUN_TIMEOUT).await
    }
}

/// The connector's server name and a `claude` runner on the active profile.
pub(crate) fn parts(w: &crate::wire::Wire) -> Result<(Arc<dyn SlackRun>, String), String> {
    let cfg = w.orchestrator.cfg();
    let profile = w.orchestrator.active_profile();
    let Some(server) = crate::connect::slack_server(&cfg, &profile) else {
        return Err("No Slack connector found in Claude (see docs/SLACK_THREADS.md)".into());
    };
    let (bin, claude) = crate::summarise::claude_for(&cfg, &profile);
    Ok((Arc::new(Run { bin, claude }), server))
}

fn poster(w: &crate::wire::Wire) -> Result<ClaudeSlack, String> {
    let (run, server) = parts(w)?;
    Ok(ClaudeSlack::new(run, &server, MODEL, BUDGET_USD))
}

fn outcome(r: Result<Posted, SlackPostError>) -> SlackOutcome {
    match r {
        Ok(p) => SlackOutcome::Posted {
            channel: p.channel,
            ts: p.ts,
        },
        Err(SlackPostError::Thread { posted, error }) => SlackOutcome::Partial {
            channel: posted.channel,
            ts: posted.ts,
            error,
        },
        Err(e) => SlackOutcome::Failed(e.to_string()),
    }
}

pub fn gui_hooks(w: &Arc<crate::wire::Wire>) -> neil_ui::handle::SlackHooks {
    let rt = tokio::runtime::Handle::current();
    let (a, b) = (w.clone(), w.clone());
    let (rt_a, rt_b) = (rt.clone(), rt);
    neil_ui::handle::SlackHooks {
        post: Arc::new(move |channel, root, thread| {
            let p = match poster(&a) {
                Ok(p) => p,
                Err(e) => return SlackOutcome::Failed(e),
            };
            let post = ThreadPost {
                channel,
                root,
                thread,
            };
            outcome(rt_a.block_on(post_root_with_thread(&p, &Redactor::default(), &post)))
        }),
        retry: Arc::new(move |channel, ts, thread| {
            let p = match poster(&b) {
                Ok(p) => p,
                Err(e) => return SlackOutcome::Failed(e),
            };
            let root = Posted { channel, ts };
            match rt_b.block_on(retry_thread(&p, &Redactor::default(), &root, &thread)) {
                Ok(()) => SlackOutcome::ThreadRetried,
                Err(SlackPostError::Thread { posted, error }) => SlackOutcome::Partial {
                    channel: posted.channel,
                    ts: posted.ts,
                    error,
                },
                Err(e) => SlackOutcome::Failed(e.to_string()),
            }
        }),
    }
}
