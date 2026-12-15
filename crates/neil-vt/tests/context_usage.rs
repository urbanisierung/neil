use neil_vt::context::{ContextUsage, parse_context_usage};

const SCREEN: &str = r"> /context
  ⎿  Context Usage
     ⛁ ⛀ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁   claude-sonnet-4-5 · 70k/200k tokens (35%)
     ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁
     ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁   ⛁ System prompt: 2.6k tokens (1.3%)
     ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛀ ⛶ ⛶ ⛶   ⛁ System tools: 13.4k tokens (6.7%)
     ⛶ ⛶ ⛶ ⛶ ⛶ ⛶ ⛶ ⛶ ⛶ ⛶   ⛁ MCP tools: 1.3k tokens (0.6%)
                           ⛁ Memory files: 3.6k tokens (1.8%)
                           ⛁ Messages: 49.2k tokens (24.6%)
                           ⛶ Free space: 85k (42.6%)
                           ⛝ Autocompact buffer: 45.0k tokens (22.5%)

     MCP tools · /mcp
     └ mcp__ide__getDiagnostics (ide): 611 tokens
     └ mcp__ide__executeCode (ide): 682 tokens

     Memory files · /memory
     └ Project (/home/u/app/CLAUDE.md): 3.6k tokens
";

fn parsed() -> ContextUsage {
    parse_context_usage(SCREEN).expect("parses")
}

#[test]
fn header_totals() {
    let c = parsed();
    assert_eq!(c.model.as_deref(), Some("claude-sonnet-4-5"));
    assert_eq!(c.used, 70_000);
    assert_eq!(c.max, 200_000);
    assert_eq!(c.pct, 35);
}

#[test]
fn legend_rows_in_screen_order() {
    let c = parsed();
    let labels: Vec<_> = c.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "System prompt",
            "System tools",
            "MCP tools",
            "Memory files",
            "Messages",
            "Free space",
            "Autocompact buffer"
        ]
    );
    let free = &c.rows[5];
    assert_eq!(free.tokens, 85_000);
    assert!((free.pct - 42.6).abs() < 0.01);
    assert_eq!(c.rows[1].tokens, 13_400);
}

#[test]
fn detail_lists() {
    let c = parsed();
    assert_eq!(
        c.mcp_tools,
        [
            "mcp__ide__getDiagnostics (ide)",
            "mcp__ide__executeCode (ide)"
        ]
    );
    assert_eq!(c.memory_files, ["Project (/home/u/app/CLAUDE.md)"]);
}

#[test]
fn no_header_is_none() {
    assert!(parse_context_usage("working...\n87% context left").is_none());
    assert!(parse_context_usage("").is_none());
}

#[test]
fn plain_numbers_and_millions() {
    let c = parse_context_usage("opus · 950/1M tokens (0%)\n Messages: 900 tokens (0.1%)").unwrap();
    assert_eq!(c.used, 950);
    assert_eq!(c.max, 1_000_000);
    assert_eq!(c.rows[0].tokens, 900);
}

#[test]
fn newest_block_wins() {
    let two =
        format!("{SCREEN}\nlater\nopus · 120k/200k tokens (60%)\n Messages: 99k tokens (49.5%)\n");
    let c = parse_context_usage(&two).unwrap();
    assert_eq!(c.pct, 60);
    assert_eq!(c.rows.len(), 1);
    assert!(c.mcp_tools.is_empty());
}
