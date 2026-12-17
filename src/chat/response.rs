//! Renders the kernel's event stream in the terminal (status, answer, token usage) and answers
//! the dialogs: confirm, input, select and scripts (classified by the guard, sudo handled here).

use std::time::{Duration, Instant};

use super::{Elevation, Password, SudoAuth};
use crate::{guard, prelude::*, utils};

use osy_share::{CommandResult, Dialog, Event, ScriptLang};
use rigging::{
    Stylize,
    render::SubWidgetPosition,
    style::{Align, LineStyle, SpinnerStyle},
    widgets::Confirm,
};

/// Attempts to type the sudo password.
const SUDO_ATTEMPTS: usize = 3;

/// Appends a persistent block (e.g. an error) to the answer buffer.
///
/// Blocks live in the answer itself, so later `Answer`, `Thinking` and
/// `Finish` events can never overwrite them.
fn push_block(buf: &mut String, block: &str) {
    if !buf.is_empty() {
        if !buf.ends_with('\n') {
            buf.push('\n');
        }
        buf.push('\n');
    }
    buf.push_str(block);
    buf.push_str("\n\n");
}

/// Renders CLI response widget.
pub async fn render_response<T>(url: String, body: T) -> Result<()>
where
    T: Serialize + Send + 'static,
{
    let cfg = Config::get();
    let port = cfg.server.port;
    let base_url = format!("http://127.0.0.1:{port}");
    let brand_color = cfg.theme.brand_color();
    let alt_color = cfg.theme.alt_color();
    let blink_color = cfg.theme.blink_color();

    let timestamp = Local::now().format("%a %I:%M %p").to_string();

    utils::text_widget("")
        .title(format!(" {timestamp} ").with(brand_color), Align::TopLeft)
        .spinner_style(SpinnerStyle::MiniDots)
        .spinner_color(brand_color)
        .prefix_line(LineStyle::Solid)
        .prefix_color(alt_color)
        .blink_color(blink_color)
        .handler(move |mut ctx| async move {
            let mut full_response = String::new();
            let mut status_msg: Option<String> = None;
            let mut usage_line: Option<String> = None;

            // execution timer that updates once per second
            let started_at = Instant::now();
            let mut ticker = tokio::time::interval(Duration::from_secs(1));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            // establish async SSE event stream connection with server
            let res = Client::tcp()
                .post(&url)
                .json(&body)
                .stream::<Event>(1024)
                .await;

            match res {
                Ok(mut stream) => {
                    let mut received_any_event = false;
                    // set once the stream ended in a way the user has already been told about
                    let mut finished = false;

                    let format_elapsed = |d: Duration| -> String {
                        let secs = d.as_secs();
                        if secs >= 60 {
                            format!("{}m {:02}s", secs / 60, secs % 60)
                        } else {
                            format!("{secs}s")
                        }
                    };

                    let update_ui = |state: &mut String,
                                     resp: &str,
                                     status: Option<&str>,
                                     elapsed: Option<Duration>| {
                        let timer_str = elapsed
                            .map(|d| format!("{}", format!("[{}]", format_elapsed(d)).dim()));

                        let combined_status = match (status, timer_str) {
                            (Some(st), Some(tm)) => Some(format!("{st} {tm}")),
                            (Some(st), None) => Some(st.to_string()),
                            (None, Some(tm)) => Some(tm),
                            (None, None) => None,
                        };

                        match (resp.is_empty(), combined_status.as_deref()) {
                            (true, Some(st)) => *state = st.to_string(),
                            (false, Some(st)) => *state = format!("{}\n\n{st}", resp.trim_end()),
                            (_, None) => *state = resp.to_string(),
                        }
                    };

                    // process streaming tokens and update widget buffer in real time
                    loop {
                        tokio::select! {
                            _ = ticker.tick() => {
                                update_ui(
                                    &mut ctx.state,
                                    &full_response,
                                    status_msg.as_deref(),
                                    Some(started_at.elapsed()),
                                );
                                ctx.sync();
                                ctx.notify();
                            }

                            maybe_event = stream.recv() => {
                                let event = match maybe_event {
                                    Some(Ok(event)) => event,
                                    // transport / SSE parsing error: show it instead of
                                    // silently treating it as a normal end of stream
                                    Some(Err(err)) => {
                                        push_block(
                                            &mut full_response,
                                            &format!("{} Stream failed: {err}", "Error:".red().bold()),
                                        );
                                        update_ui(&mut ctx.state, &full_response, None, None);
                                        ctx.sync();
                                        ctx.notify();
                                        finished = true; // the error is already shown
                                        break;
                                    }
                                    None => break,
                                };
                                received_any_event = true;

                                match event {
                                    Event::Thinking(status) => {
                                        status_msg = Some(format!("{}", status.italic().dim()));
                                        update_ui(
                                            &mut ctx.state,
                                            &full_response,
                                            status_msg.as_deref(),
                                            Some(started_at.elapsed()),
                                        );
                                        ctx.sync();
                                        ctx.notify();
                                    }
                                    Event::Answer(chunk) => {
                                        status_msg = None;
                                        full_response.push_str(&chunk);
                                        update_ui(
                                            &mut ctx.state,
                                            &full_response,
                                            status_msg.as_deref(),
                                            Some(started_at.elapsed()),
                                        );
                                        ctx.sync();
                                        ctx.notify();
                                    }
                                    Event::Error(err) => {
                                        let formatted_err = if let Some((title, msg)) = err.split_once(':')
                                        {
                                            format!(
                                                "{} {} {msg}",
                                                "Error:".red().bold(),
                                                title.trim().red().bold(),
                                            )
                                        } else {
                                            format!("{} {}", "Error:".red().bold(), err.trim())
                                        };

                                        // errors are part of the answer: nothing can erase them later
                                        push_block(&mut full_response, &formatted_err);
                                        status_msg = None;
                                        update_ui(
                                            &mut ctx.state,
                                            &full_response,
                                            None,
                                            Some(started_at.elapsed()),
                                        );
                                        ctx.sync();
                                        ctx.notify();
                                    }

                                    // --- Interactive Dialog Event Handling ---
                                    Event::Dialog(dialog_event) => match dialog_event {
                                        // script execution on this machine (confirmation, sudo, capture)
                                        Dialog::Script {
                                            id,
                                            code,
                                            needs_confirm,
                                            lang,
                                        } => {
                                            // only a shell script can ask for root
                                            let use_sudo =
                                                lang == ScriptLang::Shell && guard::uses_sudo(&code);

                                            // 1. the user sees the script and decides. `needs_confirm`
                                            // is `false` only for a sender that has already asked the
                                            // user itself (`Dialog::confirmed_script`, agents). Otherwise
                                            // the client classifies the script by itself (`guard`):
                                            // read-only scripts run silently, everything else (and
                                            // anything dangerous) asks. The model's `run_command` always
                                            // sends `true`: it cannot skip the check.
                                            let assessment = guard::assess(lang, &code);
                                            let mode = Config::get().execution.script_confirm;
                                            let mut approved = true;
                                            if needs_confirm && guard::needs_confirmation(mode, &assessment) {
                                                let confirm_block =
                                                    utils::confirm_widget(super::confirm_prompt(
                                                        &code,
                                                        lang,
                                                        use_sudo,
                                                        assessment.warning(),
                                                    ));

                                                approved = matches!(
                                                    ctx.show_sub_widget(
                                                        confirm_block,
                                                        SubWidgetPosition::Replace,
                                                    )
                                                    .await,
                                                    Ok(Some(Confirm::Yes)) | Ok(Some(Confirm::Always))
                                                );
                                            }

                                            // 2. privileges: the WHOLE script runs as root, the password
                                            // goes to sudo's stdin and is never stored on disk
                                            let mut refusal: Option<String> = if approved {
                                                None
                                            } else {
                                                Some(
                                                    "The user declined to run the script. Do not run it \
                                                     again: ask the user what they want instead."
                                                        .to_string(),
                                                )
                                            };
                                            let mut passwordless = false;
                                            let mut password: Option<Password> = None;

                                            if approved && use_sudo {
                                                match super::sudo_probe().await {
                                                    SudoAuth::Ready => passwordless = true,
                                                    SudoAuth::Unavailable(why) => {
                                                        refusal = Some(format!("sudo is not available: {why}"));
                                                    }
                                                    SudoAuth::NeedsPassword => {
                                                        // a fresh password from the previous script
                                                        if let Some(cached) = super::cached_password() {
                                                            if super::sudo_check_password(&cached).await {
                                                                password = Some(cached);
                                                            } else {
                                                                super::forget_password();
                                                            }
                                                        }

                                                        let mut attempt = 0;
                                                        while password.is_none() && attempt < SUDO_ATTEMPTS {
                                                            attempt += 1;
                                                            let title = if attempt == 1 {
                                                                " [sudo] password required "
                                                            } else {
                                                                " [sudo] wrong password, try again "
                                                            };
                                                            let input_block = utils::input_widget()
                                                                .title(
                                                                    title.bold().with(brand_color),
                                                                    Align::TopLeft,
                                                                )
                                                                .margin_bottom(1)
                                                                .secret(true);

                                                            match ctx
                                                                .show_sub_widget(
                                                                    input_block,
                                                                    SubWidgetPosition::Replace,
                                                                )
                                                                .await
                                                            {
                                                                Ok(Some(typed)) if !typed.is_empty() => {
                                                                    let typed = Password::new(
                                                                        typed.trim_end_matches(['\r', '\n']),
                                                                    );
                                                                    if super::sudo_check_password(&typed).await {
                                                                        super::remember_password(&typed);
                                                                        password = Some(typed);
                                                                    }
                                                                }
                                                                // cancelled or left empty
                                                                _ => {
                                                                    refusal = Some(
                                                                        "The sudo password was not provided."
                                                                            .to_string(),
                                                                    );
                                                                    break;
                                                                }
                                                            }
                                                        }

                                                        if password.is_none() && refusal.is_none() {
                                                            refusal = Some(format!(
                                                                "Incorrect sudo password ({SUDO_ATTEMPTS} attempts)."
                                                            ));
                                                        }
                                                    }
                                                }
                                            }

                                            // 3. run (or report the refusal)
                                            let result_payload: CommandResult = match refusal {
                                                Some(reason) => super::failure(reason),
                                                None => {
                                                    let heading = match (lang, use_sudo) {
                                                        (ScriptLang::Python, _) => "Executing Python:",
                                                        (_, true) => "Executing script as root:",
                                                        (_, false) => "Executing script:",
                                                    };
                                                    let running_status = format!(
                                                        "{}\n{}",
                                                        heading.yellow().bold(),
                                                        code.lines()
                                                            .map(|l| format!("  {l}"))
                                                            .collect::<Vec<_>>()
                                                            .join("\n")
                                                            .dim()
                                                    );

                                                    status_msg = Some(running_status);
                                                    update_ui(
                                                        &mut ctx.state,
                                                        &full_response,
                                                        status_msg.as_deref(),
                                                        Some(started_at.elapsed()),
                                                    );
                                                    ctx.sync();
                                                    ctx.notify();

                                                    let elevation = match (&password, passwordless) {
                                                        (Some(pw), _) => Elevation::Password(pw),
                                                        (None, true) => Elevation::Passwordless,
                                                        (None, false) => Elevation::User,
                                                    };

                                                    // while the script is running, continue to update the stopwatch
                                                    let run = super::run_code(&code, lang, elevation);
                                                    tokio::pin!(run);

                                                    loop {
                                                        tokio::select! {
                                                            res = &mut run => break res,
                                                            _ = ticker.tick() => {
                                                                update_ui(
                                                                    &mut ctx.state,
                                                                    &full_response,
                                                                    status_msg.as_deref(),
                                                                    Some(started_at.elapsed()),
                                                                );
                                                                ctx.sync();
                                                                ctx.notify();
                                                            }
                                                        }
                                                    }
                                                }
                                            };
                                            // the password is overwritten with zeros here
                                            drop(password);

                                            let callback_url = format!("{base_url}/callback/{id}");
                                            let _ = Client::tcp()
                                                .post(&callback_url)
                                                .json(&result_payload)
                                                .send()
                                                .await;

                                            status_msg = None;
                                            update_ui(
                                                &mut ctx.state,
                                                &full_response,
                                                status_msg.as_deref(),
                                                Some(started_at.elapsed()),
                                            );
                                            ctx.sync();
                                            ctx.notify();
                                        }

                                        // action confirmation [y/n]
                                        Dialog::Confirm {
                                            id,
                                            prompt,
                                            default,
                                        } => {
                                            let mut confirm_block = utils::confirm_widget(&prompt);
                                            if let Some(def) = default {
                                                confirm_block = confirm_block.default(def);
                                            }

                                            if let Ok(value) = ctx
                                                .show_sub_widget(confirm_block, SubWidgetPosition::Replace)
                                                .await
                                            {
                                                let callback_url = format!("{base_url}/callback/{id}");
                                                let _ = Client::tcp()
                                                    .post(&callback_url)
                                                    .json(&value)
                                                    .send()
                                                    .await;
                                            }
                                        }

                                        // text input (single line, multiline or secret)
                                        Dialog::Input {
                                            id,
                                            prompt,
                                            placeholder,
                                            default,
                                            multiline,
                                            secret,
                                        } => {
                                            let mut input_block = utils::input_widget()
                                                .title(prompt.bold().with(brand_color), Align::TopLeft)
                                                .margin_bottom(1);

                                            if secret {
                                                // hidden input is a single line without a pre-filled value
                                                input_block = input_block.secret(true);
                                            } else {
                                                input_block = input_block.multiline(multiline);
                                                if let Some(def) = default {
                                                    input_block = input_block.default_val(def);
                                                }
                                            }
                                            if let Some(ph) = placeholder {
                                                input_block = input_block.placeholder(ph.with(alt_color));
                                            }

                                            if let Ok(res) = ctx
                                                .show_sub_widget(input_block, SubWidgetPosition::Replace)
                                                .await
                                            {
                                                let callback_url = format!("{base_url}/callback/{id}");
                                                let _ = Client::tcp()
                                                    .post(&callback_url)
                                                    .json(&res)
                                                    .send()
                                                    .await;
                                            }
                                        }

                                        // select menu
                                        Dialog::Select { id, prompt, items } => {
                                            let select_block = utils::select_widget(prompt, items);

                                            if let Ok(value) = ctx
                                                .show_sub_widget(select_block, SubWidgetPosition::Replace)
                                                .await
                                            {
                                                let callback_url = format!("{base_url}/callback/{id}");
                                                let _ = Client::tcp()
                                                    .post(&callback_url)
                                                    .json(&value)
                                                    .send()
                                                    .await;
                                            }
                                        }
                                    },

                                    Event::Usage {
                                        prompt_tokens,
                                        completion_tokens,
                                        estimated,
                                    } => {
                                        let approx = if estimated { "~" } else { "" };
                                        let total_time = format_elapsed(started_at.elapsed());
                                        usage_line = Some(format!(
                                            "tokens {approx}{prompt_tokens} in / {approx}{completion_tokens} out · {total_time}"
                                        ));
                                    }

                                    // kernel-internal marker of a built-in tool: nothing to show

                                    Event::Finish => {
                                        finished = true;

                                        // the token footer is the last line of the finished answer
                                        let footer = usage_line.take().map(|u| format!("{}", u.italic().dim()));
                                        update_ui(
                                            &mut ctx.state,
                                            &full_response,
                                            footer.as_deref(),
                                            None,
                                        );
                                        break;
                                    }
                                }
                            }
                        }
                    }

                    // the stream closed without `Finish` and without an error we already showed
                    if !finished {
                        let msg = if received_any_event {
                            format!(
                                "{} Connection closed before the response was finished",
                                "Error:".red().bold()
                            )
                        } else {
                            format!(
                                "{} Server returned empty response (Check status/URL: {url})",
                                "Error:".red().bold()
                            )
                        };
                        push_block(&mut full_response, &msg);
                        update_ui(&mut ctx.state, &full_response, None, None);
                    }

                    ctx.sync();
                    ctx.notify();
                }
                Err(err) => {
                    *ctx.state = format!("\n{} Connection failed: {err}", "Error:".red().bold());
                    ctx.sync();
                    ctx.notify();
                }
            }
            ctx.finish();
        })
        .render()
        .await?;

    Ok(())
}
