use crate::appearance::Colors;
use gpui::{prelude::*, *};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Debug)]
pub struct Message {
    pub id: String,
    pub role: String,
    pub body: String,
    pub activity: Option<Activity>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Activity {
    pub context: String,
    pub output: String,
    pub status: String,
    pub exit_code: Option<i64>,
    pub command: Option<String>,
    pub agent_id: Option<String>,
    pub agent_path: Option<String>,
}

impl Activity {
    fn failed(&self) -> bool {
        self.status == "failed"
            || self.status == "declined"
            || self.exit_code.is_some_and(|exit_code| exit_code != 0)
    }
}

fn markdown(source: &str, c: Colors) -> StyledText {
    let mut text = String::new();
    let mut spans: Vec<(Range<usize>, HighlightStyle)> = vec![];
    let mut lists = vec![];
    let (mut heading, mut strong, mut italic, mut strike, mut quote, mut link, mut code) =
        (false, 0usize, 0usize, 0usize, 0usize, 0usize, false);
    let newline = |s: &mut String| {
        if !s.is_empty() && !s.ends_with('\n') {
            s.push('\n');
        }
    };
    let options = Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES;
    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(Tag::Heading { .. }) => {
                newline(&mut text);
                heading = true;
            }
            Event::End(TagEnd::Heading(_)) => {
                heading = false;
                newline(&mut text);
            }
            Event::Start(Tag::BlockQuote(_)) => {
                newline(&mut text);
                quote += 1;
                text.push_str("│ ");
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                quote = quote.saturating_sub(1);
                newline(&mut text);
            }
            Event::Start(Tag::Strong) => strong += 1,
            Event::End(TagEnd::Strong) => strong = strong.saturating_sub(1),
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => strike += 1,
            Event::End(TagEnd::Strikethrough) => strike = strike.saturating_sub(1),
            Event::Start(Tag::Link { .. }) => link += 1,
            Event::End(TagEnd::Link) => link = link.saturating_sub(1),
            Event::Start(Tag::CodeBlock(_)) => {
                newline(&mut text);
                code = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                code = false;
                newline(&mut text);
            }
            Event::Start(Tag::Table(_)) => newline(&mut text),
            Event::End(TagEnd::Table) => newline(&mut text),
            Event::Start(Tag::TableRow) => newline(&mut text),
            Event::End(TagEnd::TableRow) => newline(&mut text),
            Event::Start(Tag::TableCell) => {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push_str("  │  ");
                }
            }
            Event::End(TagEnd::TableCell) => {}
            Event::Start(Tag::List(start)) => lists.push(start),
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                newline(&mut text);
            }
            Event::Start(Tag::Item) => {
                newline(&mut text);
                text.push_str(&"  ".repeat(lists.len().saturating_sub(1)));
                if let Some(Some(n)) = lists.last_mut() {
                    text.push_str(&format!("{n}. "));
                    *n = n.saturating_add(1);
                } else {
                    text.push_str("• ");
                }
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item) | Event::HardBreak | Event::SoftBreak => {
                newline(&mut text)
            }
            Event::TaskListMarker(done) => text.push_str(if done { "☑ " } else { "☐ " }),
            Event::Text(_) | Event::Code(_) | Event::InlineHtml(_) | Event::Html(_) => {
                let inline = matches!(event, Event::Code(_));
                let value = match event {
                    Event::Text(t) | Event::Code(t) | Event::InlineHtml(t) | Event::Html(t) => t,
                    _ => unreachable!(),
                };
                let start = text.len();
                text.push_str(&value);
                if start < text.len()
                    && (inline
                        || code
                        || heading
                        || quote > 0
                        || link > 0
                        || strong > 0
                        || italic > 0
                        || strike > 0)
                {
                    spans.push((
                        start..text.len(),
                        HighlightStyle {
                            color: if inline || code {
                                Some(c.blue)
                            } else if heading {
                                Some(c.accent)
                            } else if link > 0 {
                                Some(c.blue)
                            } else if quote > 0 {
                                Some(c.dim)
                            } else {
                                None
                            },
                            background_color: (inline || code).then_some(c.blue.opacity(0.10)),
                            font_weight: (heading || strong > 0).then_some(FontWeight::BOLD),
                            font_style: (italic > 0).then_some(FontStyle::Italic),
                            strikethrough: (strike > 0).then_some(StrikethroughStyle::default()),
                            underline: (link > 0).then_some(UnderlineStyle {
                                thickness: px(1.),
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    ));
                }
            }
            Event::Rule => {
                newline(&mut text);
                text.push_str("─────\n");
            }
            _ => {}
        }
    }
    StyledText::new(text).with_highlights(spans)
}

pub fn message(row: &Message, c: Colors, compact: bool) -> Div {
    let (name, tint, inset) = match row.role.as_str() {
        "user" => ("你", c.blue, true),
        "assistant" => ("Codex", c.accent, false),
        "error" => ("错误", rgb(0xff9686).into(), true),
        "interrupted" => ("■", c.amber, true),
        "tool" | "commandExecution" => {
            let activity = row.activity.as_ref();
            let color = match activity {
                Some(activity) if activity.failed() => rgb(0xff9686).into(),
                Some(activity) if activity.status == "inProgress" => c.blue,
                Some(activity) if activity.command.is_some() => c.accent,
                _ => c.blue,
            };
            ("工具", color, false)
        }
        "reasoning" => ("思考", c.dim, false),
        _ => ("事件", c.amber, false),
    };
    let body = if compact {
        row.body
            .lines()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        row.body.clone()
    };
    let body = if matches!(row.role.as_str(), "assistant" | "user") {
        markdown(&body, c)
    } else {
        StyledText::new(body)
    };
    let mut row_view = div()
        .w_full()
        .px_3()
        .py_2()
        .rounded_md()
        .flex()
        .flex_col()
        .gap_1()
        .when(inset, |d| {
            d.bg(tint.opacity(0.065))
                .border_l_2()
                .border_color(tint.opacity(0.45))
        })
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tint)
                .child(name),
        )
        .child(body);

    if let Some(activity) = row.activity.as_ref() {
        if activity.status == "inProgress" {
            if let Some(line) = activity.output.lines().last() {
                row_view = row_view.child(
                    div()
                        .pl_5()
                        .text_color(c.blue)
                        .truncate()
                        .child(line.chars().take(300).collect::<String>()),
                );
            }
        }
    }
    row_view
}
