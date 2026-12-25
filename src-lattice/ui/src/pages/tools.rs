use super::*;
use crate::workflows::Tool;

fn tabs(active: Tool) -> El<Msg> {
    let tabs = [
        (Tool::Password, "Password", "key"),
        (Tool::Passphrase, "Passphrase", "file-key"),
        (Tool::Strength, "Strength", "shield-alert"),
    ];
    el("div")
        .class("settings-tabs")
        .attr("role", "tablist")
        .attr("aria-label", "Tools")
        .child(selection::marker())
        .children(
            tabs.into_iter()
                .enumerate()
                .map(|(i, (mode, label, glyph))| {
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
                        .child(icon(glyph, 15, 1.9))
                        .child(el("span").text(label))
                }),
        )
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
    let change = if phrase {
        WorkflowMsg::ToolsWords
    } else {
        WorkflowMsg::ToolsLength
    };
    let stepper = el("div")
        .class("length-stepper")
        .child(
            action(&format!("tools-{name}-minus"), "", change(value - 1))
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
            action(&format!("tools-{name}-plus"), "", change(value + 1))
                .attr("aria-label", &format!("More {unit}"))
                .attr_if("disabled", "", value == max)
                .text("+"),
        );
    el("div")
        .child(
            el("div")
                .class("length-setting")
                .child(el("div").child(el("strong").text(label)))
                .child(stepper),
        )
        .child(
            el("input")
                .class("length-range")
                .id("tools-range")
                .attr("aria-label", label)
                .range(min as f64, max as f64, 1., value as f64)
                .on_input(move |v| Msg::Workflow(change(v.parse().unwrap_or(value)))),
        )
        .child(
            el("div")
                .class("range-ends")
                .child(el("span").text(min.to_string()))
                .child(el("span").text(max.to_string())),
        )
}

impl Desktop {
    fn generator_settings(&self) -> El<Msg> {
        let tools = &self.workflows.tools;
        let settings = el("div").class("generator-settings");
        let choices = el("div").class("character-setting");
        let toggles = el("div").class("generator-toggles");
        if tools.mode == Tool::Passphrase {
            let opts = tools.passphrase_opts;
            let separator = el("div").class("generator-toggles").children(
                [
                    ("dash", "Dash", '-'),
                    ("space", "Space", ' '),
                    ("dot", "Dot", '.'),
                    ("underscore", "Underscore", '_'),
                ]
                .into_iter()
                .map(|(name, label, value)| {
                    toggle(
                        &format!("separator-{name}"),
                        label,
                        opts.separator == value,
                        WorkflowMsg::ToolsSeparator(value),
                    )
                }),
            );
            settings.child(length(opts.words, true)).child(
                choices
                    .child(el("div").child(el("strong").text("Separator")))
                    .child(separator)
                    .child(
                        toggles
                            .class("phrase-options")
                            .child(toggle(
                                "toggle-cap",
                                "Capitalize words",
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
                    .child(el("span").class("toggle-switch").child(el("span")))
                    .child(
                        el("span")
                            .child(el("strong").text("Avoid similar characters"))
                            .child(el("small").text("Skip letters and numbers that look alike.")),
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
        let title = match state.mode {
            Tool::Password => "Generated password",
            Tool::Passphrase => "Generated passphrase",
            Tool::Strength => "Password strength",
        };
        let heading = el("div")
            .class("output-heading")
            .child(el("span").text(title))
            .children((!value.is_empty()).then(|| {
                el("span")
                    .class("strength-label")
                    .class_if("weak", strength == "Weak")
                    .class_if("fair", strength == "Fair")
                    .attr("role", "status")
                    .text(strength)
            }));
        let field = if checking {
            el("div")
                .class("strength-input-row")
                .child(
                    el("input")
                        .class("strength-input")
                        .id("tools-check")
                        .attr("type", "password")
                        .attr("placeholder", "Enter a password")
                        .attr("aria-label", "Password to check")
                        .secret_value(value)
                        .on_secret_input(|s| Msg::Workflow(WorkflowMsg::ToolsCheck(s))),
                )
                .child(button(
                    "tools-clear",
                    "Clear",
                    WorkflowMsg::ToolsCheck(Secret::new()),
                ))
        } else {
            el("div")
                .class("output-value")
                .child(
                    el("code")
                        .id("tools-output")
                        .class_if("placeholder", value.is_empty())
                        .text(if value.is_empty() {
                            "Generate a new value"
                        } else {
                            value.expose()
                        }),
                )
                .child(symbol(
                    "tools-regenerate",
                    "refresh",
                    "Generate again",
                    WorkflowMsg::ToolsRegenerate,
                ))
        };
        let meter = el("div").class("strength-track").child(
            el("span")
                .class(&strength.to_ascii_lowercase())
                .style(&format!("width:{score}%")),
        );
        let mut output = el("div")
            .class("password-output")
            .child(heading)
            .child(field)
            .child(meter)
            .child(
                el("div")
                    .class("output-meta")
                    .child(el("span").text(quantity(value.expose().chars().count(), "character"))),
            );
        if checking {
            output=output.child(
                el("p").class("strength-privacy-note")
                   .text("This estimate uses length and character variety. Leaving this tab clears the password."),
            );
        } else {
            output =
                output
                    .children(state.error.map(notice))
                    .children(self.copy.status())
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
                                button("tools-use", "Use in a login", WorkflowMsg::ToolsUse)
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
                                .child(el("h2").text("Password tools")),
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
