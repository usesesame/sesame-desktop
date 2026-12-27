use super::*;
use crate::workflows::Tool;

const SIMILAR: &str = "Leaves out letters and numbers that look alike, such as 0 and O.";

fn tabs(active: Tool) -> El<Msg> {
    let tabs = [
        (Tool::Password, "Password"),
        (Tool::Passphrase, "Passphrase"),
        (Tool::Strength, "Strength"),
    ];
    el("div")
        .class("settings-tabs tool-tabs")
        .attr("role", "tablist")
        .attr("aria-label", "Tools")
        .child(selection::marker())
        .children(tabs.into_iter().enumerate().map(|(i, (mode, label))| {
            action(mode.id(), "", WorkflowMsg::ToolsMode(mode))
                .key(mode.id())
                .class_if("active", active == mode)
                .attr("role", "tab")
                .attr("aria-controls", "tools-panel")
                .attr("aria-selected", &(active == mode).to_string())
                .attr("tabindex", if active == mode { "0" } else { "-1" })
                .on_key(move |key| {
                    Some(Msg::Workflow(WorkflowMsg::ToolsMode(match key.key {
                        Key::Home => Tool::Password,
                        Key::End => Tool::Strength,
                        Key::Left => tabs[(i + 2) % 3].0,
                        Key::Right => tabs[(i + 1) % 3].0,
                        _ => return None,
                    })))
                })
                .text(label)
        }))
}

fn toggle(id: &str, title: &str, selected: bool, message: WorkflowMsg) -> El<Msg> {
    action(&format!("tools-{id}"), "", message)
        .key(id)
        .class_if("active", selected)
        .attr("aria-pressed", &selected.to_string())
        .child(
            el("span")
                .class("toggle-check")
                .children(selected.then(|| icon("check", 13, 2.0))),
        )
        .child(el("span").text(title))
}

fn length(value: usize, phrase: bool) -> El<Msg> {
    let (min, max, name, label, unit) = if phrase {
        (
            4,
            crate::crypto_util::MAX_WORDS,
            "words",
            "Word count",
            "words",
        )
    } else {
        (8, 64, "len", "Password length", "characters")
    };
    let stepper = el("div")
        .class("length-stepper")
        .child(
            action(
                &format!("tools-{name}-minus"),
                "",
                WorkflowMsg::ToolsStep(value - 1),
            )
            .attr("aria-label", &format!("Fewer {unit}"))
            .attr_if("disabled", "", value == min)
            .text("−"),
        )
        .child(
            el("output")
                .attr("for", "tools-range")
                .text(value.to_string()),
        )
        .child(
            action(
                &format!("tools-{name}-plus"),
                "",
                WorkflowMsg::ToolsStep(value + 1),
            )
            .attr("aria-label", &format!("More {unit}"))
            .attr_if("disabled", "", value == max)
            .text("+"),
        );
    let at = (value.clamp(min, max) - min) as f32 * 100. / (max - min) as f32;
    el("div")
        .child(
            el("div")
                .class("length-setting")
                .child(el("div").child(el("strong").text(label)))
                .child(stepper),
        )
        .child(
            el("div")
                .class("slider")
                .child(
                    el("input")
                        .class("length-range")
                        .id("tools-range")
                        .attr("aria-label", label)
                        .range(min as f64, max as f64, 1., value as f64)
                        .on_input(move |v| {
                            Msg::Workflow(WorkflowMsg::ToolsSlide(v.parse().unwrap_or(value)))
                        }),
                )
                .child(
                    el("div")
                        .class("slider-face")
                        .attr("aria-hidden", "true")
                        .child(
                            el("span")
                                .class("slider-fill")
                                .style(&format!("width:{at}%")),
                        )
                        .child(
                            widgets::knob()
                                .style(&format!("left:calc({at}% - {:.2}px)", at * 0.26)),
                        ),
                ),
        )
}

fn characters_by_kind(value: &str) -> Vec<El<Msg>> {
    let kind = |c: char| match c {
        _ if c.is_ascii_digit() => "digit",
        _ if c.is_alphabetic() => "letter",
        _ => "symbol",
    };
    value
        .chars()
        .collect::<Vec<_>>()
        .chunk_by(|a, b| kind(*a) == kind(*b))
        .map(|run| {
            el("span")
                .class(kind(run[0]))
                .text(run.iter().collect::<String>())
        })
        .collect()
}

impl Desktop {
    fn generator_settings(&self) -> El<Msg> {
        let tools = &self.workflows.tools;
        let settings = el("div").class("generator-settings");
        let choices = el("div").class("character-setting");
        let toggles = el("div").class("generator-toggles");
        if tools.mode == Tool::Passphrase {
            let opts = tools.passphrase_opts;
            let separator = el("div")
                .class("auto-lock-options")
                .attr("role", "group")
                .attr("aria-label", "Separator")
                .child(selection::marker())
                .children(
                    [
                        ("dash", "Dash", '-'),
                        ("space", "Space", ' '),
                        ("dot", "Dot", '.'),
                        ("underscore", "Underscore", '_'),
                    ]
                    .into_iter()
                    .map(|(name, label, value)| {
                        let chosen = opts.separator == value;
                        action(
                            &format!("tools-separator-{name}"),
                            "",
                            WorkflowMsg::ToolsSeparator(value),
                        )
                        .key(name)
                        .class_if("active", chosen)
                        .attr("aria-pressed", &chosen.to_string())
                        .text(label)
                    }),
                );
            settings.child(length(opts.words, true)).child(
                choices
                    .child(
                        el("div")
                            .class("length-setting")
                            .child(el("strong").text("Separator"))
                            .child(separator),
                    )
                    .child(
                        toggles
                            .class("phrase-options")
                            .child(toggle(
                                "toggle-cap",
                                "Capitalise words",
                                opts.capitalize,
                                WorkflowMsg::ToolsToggleCapitalize,
                            ))
                            .child(toggle(
                                "toggle-num",
                                "Add a number",
                                opts.include_number,
                                WorkflowMsg::ToolsToggleNumber,
                            )),
                    ),
            )
        } else {
            let opts = tools.password_opts;
            settings
                .child(length(opts.length, false))
                .child(
                    choices
                        .child(el("div").child(el("strong").text("Characters")))
                        .child(
                            toggles
                                .child(toggle(
                                    "toggle-upper",
                                    "Uppercase",
                                    opts.uppercase,
                                    WorkflowMsg::ToolsToggleUpper,
                                ))
                                .child(toggle(
                                    "toggle-lower",
                                    "Lowercase",
                                    opts.lowercase,
                                    WorkflowMsg::ToolsToggleLower,
                                ))
                                .child(toggle(
                                    "toggle-digits",
                                    "Numbers",
                                    opts.digits,
                                    WorkflowMsg::ToolsToggleDigits,
                                ))
                                .child(toggle(
                                    "toggle-symbols",
                                    "Symbols",
                                    opts.symbols,
                                    WorkflowMsg::ToolsToggleSymbols,
                                )),
                        ),
                )
                .child(
                    action(
                        "tools-toggle-ambiguous",
                        "ambiguity-toggle",
                        WorkflowMsg::ToolsToggleAmbiguous,
                    )
                    .class_if("active", opts.exclude_ambiguous)
                    .attr("role", "switch")
                    .attr("aria-checked", &opts.exclude_ambiguous.to_string())
                    .child(el("span").class("toggle-switch").child(widgets::knob()))
                    .child(
                        el("span")
                            .class("setting-copy")
                            .child(el("strong").text("Avoid similar characters"))
                            .child(el("small").text(SIMILAR)),
                    ),
                )
        }
    }

    fn recently_generated(&self) -> El<Msg> {
        let recent = &self.workflows.tools.recent;
        el("section")
            .class("recent-generations")
            .child(el("h3").id("recent-generations").text("Recently generated"))
            .child(
                el("ul")
                    .attr("aria-labelledby", "recent-generations")
                    .children(recent.iter().enumerate().map(|(index, value)| {
                        el("li")
                            .key(index)
                            .child(el("code").text(value.expose()))
                            .child(
                                symbol(
                                    &format!("tools-recent-{index}"),
                                    "copy",
                                    "Copy this one",
                                    WorkflowMsg::ToolsCopyRecent(index),
                                )
                                .attr_if(
                                    "disabled",
                                    "",
                                    !self.store.allows_secret_release(),
                                ),
                            )
                    })),
            )
    }

    pub(crate) fn tools_view(&self) -> El<Msg> {
        let state = &self.workflows.tools;
        let checking = state.mode == Tool::Strength;
        let value = if checking {
            &state.checked
        } else {
            &state.generated
        };
        let (strength, score) = self.strength_label_for(value.expose());
        let characters = quantity(value.expose().chars().count(), "character");
        let mut heading = el("div")
            .class("output-heading")
            .child(widgets::pins(strength, score))
            .child(
                el("span")
                    .class("strength-label")
                    .attr("role", "status")
                    .text(if value.is_empty() { "" } else { strength }),
            )
            .children(
                (!value.is_empty() && state.mode != Tool::Password)
                    .then(|| el("span").class("output-meta").text(characters)),
            );
        if !checking {
            heading = heading.child(
                action(
                    "tools-regenerate",
                    "secondary-button",
                    WorkflowMsg::ToolsRegenerate,
                )
                .attr("aria-label", "Generate again")
                .child(icon("refresh", 16, 1.9))
                .child(el("span").text("New")),
            );
        }
        let field = if checking {
            el("div")
                .class("strength-input-row")
                .child(
                    el("input")
                        .class("strength-input")
                        .id("tools-check")
                        .attr("type", if state.peek { "text" } else { "password" })
                        .attr("placeholder", "Enter a password")
                        .attr("aria-label", "Password to check")
                        .secret_value(value)
                        .on_secret_input(|s| Msg::Workflow(WorkflowMsg::ToolsCheck(s))),
                )
                .child(
                    el("div")
                        .class("strength-input-tools")
                        .child(
                            symbol(
                                "tools-peek",
                                if state.peek { "eye-off" } else { "eye" },
                                if state.peek {
                                    "Hide password"
                                } else {
                                    "Show password"
                                },
                                WorkflowMsg::ToolsPeek,
                            )
                            .attr("aria-pressed", &state.peek.to_string())
                            .attr_if("disabled", "", value.is_empty()),
                        )
                        .children((!value.is_empty()).then(|| {
                            symbol(
                                "tools-clear",
                                "close",
                                "Clear",
                                WorkflowMsg::ToolsCheck(Secret::new()),
                            )
                        })),
                )
        } else {
            el("div").class("output-value").child(
                el("code")
                    .key(state.turn)
                    .id("tools-output")
                    .class_if("slid", state.slid)
                    .class_if("placeholder", value.is_empty())
                    .class_if("long", value.expose().chars().count() > 32)
                    .children(if value.is_empty() {
                        vec![el("span").text("Generate a new value")]
                    } else {
                        characters_by_kind(value.expose())
                    }),
            )
        };
        let mut output = el("div").class("password-output");
        if checking {
            let score = (!value.is_empty()).then_some(score);
            output = output
                .child(
                    el("div")
                        .class("strength-verdict")
                        .class_if("waiting", value.is_empty())
                        .child(
                            el("h3")
                                .class("security-verdict")
                                .attr("role", "status")
                                .text(if value.is_empty() {
                                    "How strong is it?"
                                } else {
                                    strength
                                }),
                        )
                        .child(opening::strength_dial(score)),
                )
                .child(field)
                .children(
                    crypto_util::password_weakness(value.expose()).map(|reason| {
                        el("p")
                            .id("strength-reason")
                            .class("strength-reason")
                            .attr("role", "status")
                            .text(reason)
                    }),
                )
                .child(
                    el("p")
                        .class("strength-privacy-note")
                        .text("Checked on this device. Nothing you type here is saved."),
                );
        } else {
            output =
                output
                    .child(heading)
                    .child(field)
                    .children(state.error.map(notice))
                    .child(
                        el("div")
                            .class("generator-footer")
                            .child(
                                primary("tools-copy", "Copy", WorkflowMsg::ToolsCopyGenerated)
                                    .attr_if(
                                        "disabled",
                                        "",
                                        value.is_empty() || !self.store.allows_secret_release(),
                                    ),
                            )
                            .child(
                                button("tools-use", "Save as a login", WorkflowMsg::ToolsUse)
                                    .attr_if("disabled", "", value.is_empty()),
                            ),
                    );
        }
        workspace(
            el("section")
                .class("tools-view")
                .child(
                    el("div")
                        .class("tools-header")
                        .child(
                            el("header")
                                .class("view-header")
                                .child(el("h2").text("Generator")),
                        )
                        .child(tabs(state.mode)),
                )
                .child(
                    el("div")
                        .class(match state.mode {
                            Tool::Password => "generator-view",
                            Tool::Passphrase => "passphrase-view",
                            Tool::Strength => "strength-checker-view",
                        })
                        .id("tools-panel")
                        .attr("role", "tabpanel")
                        .attr("aria-labelledby", state.mode.id())
                        .child(
                            el("div")
                                .class("generator-panel")
                                .child(output)
                                .children((!checking).then(|| self.generator_settings())),
                        ),
                )
                .children(
                    (!checking && !state.recent.is_empty()).then(|| self.recently_generated()),
                ),
        )
    }
}
