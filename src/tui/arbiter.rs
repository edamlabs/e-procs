use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Paragraph, Row, Table};

use crate::model::{ArbiterState, Device, Phase, Reading, Step, Tenant, TenantKind};
use crate::tui::app::App;
use crate::tui::view::{MARK, SELECTED, bytes};

/// Under this width the table drops its request and needs columns.
const NARROW: u16 = 100;
/// A state file older than this means the daemon stopped rewriting it (it does every ~2 s).
const STALE: f64 = 10.0;
const FOOT: u16 = 8;
pub const TINT: Color = Color::LightCyan;

// ##### FORMAT #####

/// Cells of a `width` bar for each part, then the free remainder last. Edges are rounded cumulatively and the
/// running total is clamped to the card, so the cells never sum past `width` whatever the parts claim.
#[must_use]
pub fn cells(total: u64, parts: &[u64], width: usize) -> Vec<usize> {
    let (total, wide) = (u128::from(total), width as u128);
    let (mut cum, mut edge) = (0u128, 0usize);
    let mut out: Vec<usize> = parts
        .iter()
        .map(|&p| {
            cum = (cum + u128::from(p)).min(total);
            let to = (cum * wide * 2 + total)
                .checked_div(total * 2)
                .map_or(0, |e| usize::try_from(e).unwrap_or(width).min(width));
            let n = to - edge;
            edge = to;
            n
        })
        .collect();
    out.push(width - edge);
    out
}

/// Time left until a session expires: `mm:ss` under an hour, `Hh MMm` under 100 h, `>99h` beyond; `—` with
/// none, `00:00` once expired.
#[must_use]
pub fn left(expires_at: Option<f64>, now: f64) -> String {
    expires_at.map_or_else(
        || "—".to_owned(),
        |at| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let secs = (at - now).max(0.0) as u64;
            match secs {
                s if s < 3600 => format!("{:02}:{:02}", s / 60, s % 60),
                s if s < 100 * 3600 => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
                _ => ">99h".to_owned(),
            }
        },
    )
}

/// How long ago, coarse: seconds, minutes, hours.
#[must_use]
pub fn ago(at: f64, now: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    match (now - at).max(0.0) as u64 {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s => format!("{}h", s / 3600),
    }
}

const fn tint(kind: TenantKind) -> Color {
    match kind {
        TenantKind::Elastic => Color::Cyan,
        TenantKind::Resident => Color::Green,
        TenantKind::Burst => Color::Yellow,
        TenantKind::Exclusive => Color::Magenta,
        TenantKind::Unknown => Color::Gray,
    }
}

const fn phase_tint(phase: Phase) -> Color {
    match phase {
        Phase::Awake => Color::Green,
        Phase::Asleep => Color::Blue,
        Phase::Stopped => Color::Red,
        Phase::Pending => Color::Yellow,
        Phase::Unknown => Color::Gray,
    }
}

fn kv(t: &Tenant) -> String {
    match (t.kind, t.kv_limit) {
        (TenantKind::Elastic, Some(limit)) => format!("{}/{}", bytes(t.kv_charged), bytes(limit)),
        (TenantKind::Elastic, None) => format!("{}/—", bytes(t.kv_charged)),
        _ => "—".to_owned(),
    }
}

// ##### PANES #####

/// One card: its bar (tenants by kind, foreign, margin, free) and a legend with the figures.
fn card(d: &Device, tenants: &[Tenant], width: usize) -> [Line<'static>; 2] {
    let mut mine: Vec<&Tenant> = tenants.iter().filter(|t| t.gpu == d.index).collect();
    // ### Biggest holder first: the bar and the legend read in the same order, and a cut line loses the smallest.
    mine.sort_by_key(|t| std::cmp::Reverse(t.measured));
    let parts: Vec<u64> = mine.iter().map(|t| t.measured).chain([d.foreign, d.margin]).collect();
    let label = format!("GPU{} ", d.index);
    let wide = width.saturating_sub(label.len());
    let bar = cells(d.total, &parts, wide);
    let used: u64 = parts.iter().sum();
    // ### Tenants alternate two glyphs so neighbours of one kind stay apart.
    let glyph = |i: usize| if i.is_multiple_of(2) { "█" } else { "▓" };
    let mut spans = vec![Span::raw(label.clone()).bold()];
    let look = |i: usize| -> (Style, &'static str) {
        match i.checked_sub(mine.len()) {
            None => (Style::new().fg(tint(mine[i].kind)), glyph(i)),
            Some(0) => (Style::new().fg(Color::Gray), "▒"),
            Some(1) => (Style::new().fg(Color::Red), "░"),
            Some(_) => (Style::new().fg(Color::DarkGray), "·"),
        }
    };
    spans.extend(bar.iter().enumerate().map(|(i, &n)| {
        let (style, g) = look(i);
        Span::styled(g.repeat(n), style)
    }));
    let mut legend = vec![
        Span::raw(" ".repeat(label.len())),
        Span::raw(format!("{} · ", bytes(d.total))).bold(),
    ];
    legend.extend(
        mine.iter()
            .enumerate()
            .filter(|(_, t)| t.measured > 0)
            .flat_map(|(i, t)| {
                [
                    Span::styled(format!("{} ", t.name), Style::new().fg(tint(t.kind))),
                    Span::raw(format!("{} ", bytes(t.measured))).dim(),
                    Span::raw(glyph(i)).fg(tint(t.kind)),
                    Span::raw("  "),
                ]
            }),
    );
    legend.push(Span::styled(
        format!("foreign {}  ", bytes(d.foreign)),
        Style::new().fg(Color::Gray),
    ));
    legend.push(Span::styled(
        format!("margin {}  ", bytes(d.margin)),
        Style::new().fg(Color::Red),
    ));
    legend.push(Span::raw(format!("free {}  ", bytes(d.total.saturating_sub(used)))).dim());
    [Line::from(spans), Line::from(legend)]
}

fn header(state: &ArbiterState, seen: f64, now: f64) -> Line<'static> {
    let age = now - seen;
    let mut spans = vec![
        Span::raw(" arbiter · "),
        Span::raw(if state.lead { "lead" } else { "standby" }),
        Span::raw(" "),
    ];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (age > STALE).then(|| spans.push(Span::raw(format!("· stale ({}s) ", age as u64)).red().bold()));
    Line::from(spans)
}

fn tenants(frame: &mut Frame, area: Rect, app: &mut App, state: &ArbiterState, now: f64) {
    let narrow = area.width < NARROW;
    let rows = state.tenants.iter().map(|t| {
        let mut cells = vec![
            Cell::from(t.name.clone()).bold(),
            Cell::from(t.kind.label()).style(Style::new().fg(tint(t.kind))),
            Cell::from(t.phase.label()).style(Style::new().fg(phase_tint(t.phase))),
            Cell::from(bytes(t.measured)),
        ];
        (!narrow).then(|| cells.push(Cell::from(bytes(t.request))));
        cells.extend([Cell::from(kv(t)), Cell::from(left(t.expires_at, now))]);
        (!narrow).then(|| cells.push(Cell::from(t.needs.join(",")).dim()));
        Row::new(cells)
    });
    let mut widths = vec![
        Constraint::Length(14),
        Constraint::Length(9),
        Constraint::Length(8),
        Constraint::Length(7),
    ];
    let mut head = vec!["TENANT", "KIND", "PHASE", "USED"];
    (!narrow).then(|| {
        widths.push(Constraint::Length(7));
        head.push("REQ");
    });
    widths.extend([Constraint::Length(11), Constraint::Length(7)]);
    head.extend(["KV", "LEFT"]);
    (!narrow).then(|| {
        widths.push(Constraint::Min(8));
        head.push("NEEDS");
    });
    let table = Table::new(rows, widths)
        .header(Row::new(head).bold())
        .row_highlight_style(SELECTED)
        .highlight_symbol(MARK)
        .block(
            Block::bordered()
                .border_style(Style::new().fg(TINT))
                .title(format!(" tenants {} ", state.tenants.len())),
        );
    app.areas.table = area;
    frame.render_stateful_widget(table, area, &mut app.tenants);
}

fn steps(frame: &mut Frame, area: Rect, title: &str, rows: Vec<Line<'static>>, none: &'static str) {
    let body = if rows.is_empty() {
        vec![Line::raw(none).dim()]
    } else {
        rows
    };
    frame.render_widget(
        Paragraph::new(body).block(Block::bordered().title(title.to_owned())),
        area,
    );
}

fn foot(frame: &mut Frame, area: Rect, state: &ArbiterState, now: f64) {
    let [plan, recent] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(area);
    let line = |s: &Step, at: Option<String>| {
        Line::from(vec![
            Span::raw(at.map_or_else(String::new, |a| format!("{a:>4} "))).dim(),
            Span::raw(format!("{} ", s.kind.label())).bold(),
            Span::raw(format!("{} ", s.tenant)),
            Span::raw(s.detail.clone()).dim(),
        ])
    };
    let rows = usize::from(area.height.saturating_sub(2));
    steps(
        frame,
        plan,
        " plan ",
        state.plan.iter().take(rows).map(|s| line(s, None)).collect(),
        "nothing to do",
    );
    steps(
        frame,
        recent,
        " recent ",
        state
            .recent
            .iter()
            .rev()
            .take(rows)
            .map(|s| line(s, s.at.map(|at| ago(at, now))))
            .collect(),
        "no actions yet",
    );
}

pub fn draw(frame: &mut Frame, area: Rect, app: &mut App, now: f64) {
    let block = Block::bordered().border_style(Style::new().fg(TINT)).title(" arbiter ");
    let (text, tone) = match app.arbiter.clone() {
        None => ("reading the arbiter state…".to_owned(), Color::Gray),
        Some(Reading::Missing(path)) => (
            format!("e-arbiter not running (no state.json at {})", path.display()),
            Color::Yellow,
        ),
        Some(Reading::Broken(why)) => (why, Color::Red),
        Some(Reading::Live { state, seen }) => {
            let devices = u16::try_from(state.devices.len() * 2 + 2).unwrap_or(u16::MAX);
            let [top, mid, bottom] = Layout::vertical([
                Constraint::Length(devices),
                Constraint::Min(3),
                Constraint::Length(FOOT),
            ])
            .areas(area);
            let width = usize::from(top.width.saturating_sub(2));
            let lines: Vec<Line> = state
                .devices
                .iter()
                .flat_map(|d| card(d, &state.tenants, width))
                .collect();
            frame.render_widget(
                Paragraph::new(lines).block(
                    Block::bordered()
                        .border_style(Style::new().fg(TINT))
                        .title(header(&state, seen, now)),
                ),
                top,
            );
            tenants(frame, mid, app, &state, now);
            foot(frame, bottom, &state, now);
            return;
        }
    };
    frame.render_widget(Paragraph::new(text).style(Style::new().fg(tone)).block(block), area);
}

// ##### TESTS #####

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::{ago, cells, draw, left};
    use crate::model::Reading;
    use crate::providers::arbiter::ArbiterDriver;
    use crate::tui::app::{App, Effect, Tab};

    const FIXTURE: &str = include_str!("../../tests/fixtures/arbiter_state.json");
    /// Ten seconds after the fixture's `at`.
    const NOW: f64 = 1_764_681_010.0;

    #[test]
    fn test_left_formats_mm_ss_dash_and_floors_at_zero() {
        assert_eq!(left(None, NOW), "—");
        assert_eq!(left(Some(NOW + 300.0), NOW), "05:00");
        assert_eq!(left(Some(NOW + 59.9), NOW), "00:59");
        assert_eq!(left(Some(NOW + 3599.9), NOW), "59:59");
        assert_eq!(left(Some(NOW + 3600.0), NOW), "1h 00m");
        assert_eq!(left(Some(NOW + 6000.0), NOW), "1h 40m");
        assert_eq!(left(Some(NOW + 100.0 * 3600.0 - 1.0), NOW), "99h 59m");
        assert_eq!(left(Some(NOW + 100.0 * 3600.0), NOW), ">99h");
        assert_eq!(left(Some(NOW + 525_933.0 * 60.0), NOW), ">99h");
        assert_eq!(left(Some(NOW - 5.0), NOW), "00:00");
    }

    #[test]
    fn test_ago_is_coarse_and_never_negative() {
        assert_eq!(ago(NOW - 12.0, NOW), "12s");
        assert_eq!(ago(NOW - 180.0, NOW), "3m");
        assert_eq!(ago(NOW - 7300.0, NOW), "2h");
        assert_eq!(ago(NOW + 3.0, NOW), "0s");
    }

    #[test]
    fn test_cells_never_exceed_the_bar_and_sum_to_it() {
        let cases: [(u64, Vec<u64>, usize); 6] = [
            (100, vec![50, 25], 40),
            (100, vec![60, 60], 40),
            (100, vec![0, 0], 40),
            (0, vec![5, 5], 40),
            (3, vec![1, 1, 1], 10),
            (
                25_757_220_864,
                vec![19_100_000_000, 1_500_000_000, 1_395_864_371, 536_870_912],
                77,
            ),
        ];
        for (total, parts, width) in cases {
            let out = cells(total, &parts, width);
            assert_eq!(out.len(), parts.len() + 1);
            assert_eq!(out.iter().sum::<usize>(), width, "{total} {parts:?}");
        }
    }

    #[test]
    fn test_cells_round_cumulatively_and_clamp_overcommit() {
        assert_eq!(cells(100, &[50, 25], 40), [20, 10, 10]);
        // ### Three thirds in ten cells: edges at 3, 7, 10, never 3+3+3.
        assert_eq!(cells(3, &[1, 1, 1], 10), [3, 4, 3, 0]);
        // ### Parts past the card are clipped: the second gets what is left, free none.
        assert_eq!(cells(100, &[60, 60], 40), [24, 16, 0]);
        assert_eq!(cells(0, &[5], 8), [0, 8]);
    }

    fn app_with(text: &str) -> App {
        let mut app = App::new();
        app.update_arbiter(ArbiterDriver::parse(text, 1_764_681_009.0));
        app.tab = Tab::Arbiter;
        app
    }

    fn render(app: &mut App, width: u16, height: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(width, height)).expect("test backend");
        term.draw(|f| draw(f, f.area(), app, NOW)).expect("draw");
        let buf = term.backend().buffer().clone();
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buf[(x, y)].symbol().to_owned())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn test_draw_fixture_shows_devices_tenants_plan_and_recent() {
        let out = render(&mut app_with(FIXTURE), 120, 30);
        for want in [
            "lead",
            "GPU0",
            "GPU1",
            "24.0G",
            "vllm",
            "elastic",
            "05:00",
            "2h 00m",
            "95.4M/1.9G",
            "set_limit vllm limit=1.9GiB",
            "19s sleep comfy",
            "whisper",
            "llama",
        ] {
            assert!(out.contains(want), "missing {want:?} in\n{out}");
        }
        assert!(!out.contains("stale"), "{out}");
    }

    #[test]
    fn test_draw_80_columns_folds_request_and_needs() {
        let out = render(&mut app_with(FIXTURE), 80, 30);
        assert!(out.contains("TENANT") && out.contains("LEFT"), "{out}");
        assert!(!out.contains("REQ") && !out.contains("NEEDS"), "{out}");
        assert!(out.lines().all(|l| l.chars().count() <= 80));
    }

    #[test]
    fn test_draw_marks_a_stale_header() {
        let mut app = App::new();
        app.update_arbiter(ArbiterDriver::parse(FIXTURE, NOW - 14.0));
        assert!(render(&mut app, 120, 30).contains("stale (14s)"));
    }

    #[test]
    fn test_draw_empty_plan_says_nothing_to_do() {
        let out = render(
            &mut app_with(r#"{"version":1,"lead":false,"devices":[],"tenants":[]}"#),
            100,
            24,
        );
        assert!(out.contains("nothing to do") && out.contains("standby"), "{out}");
    }

    #[test]
    fn test_draw_missing_and_unknown_version_say_so() {
        let mut app = App::new();
        app.update_arbiter(Reading::Missing("/x/state.json".into()));
        assert!(render(&mut app, 100, 10).contains("e-arbiter not running (no state.json at /x/state.json)"));
        app.update_arbiter(ArbiterDriver::parse(r#"{"version":9}"#, 0.0));
        assert!(render(&mut app, 100, 10).contains("version 9"));
    }

    fn press(app: &mut App, code: KeyCode) -> Effect {
        app.key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn test_keys_ask_first_and_admit_goes_through_the_arbiter() {
        let mut app = app_with(FIXTURE);
        assert_eq!(press(&mut app, KeyCode::Char('u')), Effect::None);
        assert_eq!(press(&mut app, KeyCode::Char('n')), Effect::None);
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(press(&mut app, KeyCode::Char('y')), Effect::Admit("vllm".to_owned()));
        press(&mut app, KeyCode::Char('x'));
        assert!(matches!(press(&mut app, KeyCode::Char('y')), Effect::Docker(id, _) if id == "vllm"));
        assert_eq!(
            press(&mut app, KeyCode::Char('l')),
            Effect::Logs("vllm".to_owned(), "vllm".to_owned())
        );
    }

    #[test]
    fn test_tab_cycles_procs_compose_arbiter() {
        let mut app = App::new();
        let tabs: Vec<Tab> = (0..3)
            .map(|_| {
                press(&mut app, KeyCode::Tab);
                app.tab
            })
            .collect();
        assert_eq!(tabs, [Tab::Compose, Tab::Arbiter, Tab::Procs]);
    }
}
