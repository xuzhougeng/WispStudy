//! A model service read out of a pasted text (`wisp_core::provider_text`) on 设置 › AI › 模型: 粘贴配置 in the menu of
//! 添加服务, or a whole configuration pasted into any field of the form. What was read fills in the same form, but it is
//! a draft: everything else on the page is kept as it is typed, this only once the person saves it. It is of a service
//! already in the list (its row says so) or of one more, and stays while others are looked at, until it is saved, let go
//! of, or 设置 is closed.
//!
//! The key is only ever in the masked field: no message or line here holds it.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::input::TextInput;
use crate::settings::{INPUT_W, ProviderFields, button, protocol_name, provider_head, provider_tile, row};
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::ai::Protocol;
use wisp_core::provider::{Model, Provider};
use wisp_core::provider_text::{self, Field, Found, is_blank};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// Read what is on the clipboard.
    Paste,
    /// Back to the draft from another service's page.
    Show,
    /// Into the settings, and its model asked.
    Save,
    Drop,
}

/// What was read, as the form has it now.
pub struct Draft {
    found: Found,
    /// The id of the service of the settings it is of; `None` is one more.
    at: Option<String>,
    provider: Provider,
    /// The model to be tested and added, as the field held it when the draft was last left.
    model: String,
    shown: bool,
}

impl Workspace {
    pub(crate) fn provider_draft(&mut self, what: Do, cx: &mut Context<Self>) {
        match what {
            Do::Paste => {
                let text = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
                self.read_provider(&text, cx);
            }
            Do::Show => self.show_draft(cx),
            Do::Save => self.save_draft(cx),
            Do::Drop => {
                if let Some(view) = self.settings_view.as_mut() { view.draft = None }
                let shown = self.settings_view.as_ref().map_or(0, |view| view.provider());
                self.show_provider(shown, cx);
            }
        }
    }

    /// 粘贴配置: the text read as one more service, or as one already in the list where it names that.
    pub(crate) fn read_provider(&mut self, text: &str, cx: &mut Context<Self>) {
        match provider_text::read(text) {
            Some(found) => self.hold_draft(found, false, cx),
            None => self.fail(t("剪贴板里没有认出服务地址或 API Key。先复制服务商给的地址和 Key、.env 或 curl，再点「粘贴配置」。"), cx),
        }
    }

    /// Something was pasted into a field of the form: a configuration fills in the form, anything else is the field's own words.
    pub(crate) fn pasted_in_provider(&mut self, input: Entity<TextInput>, field: Field, cx: &mut Context<Self>) {
        for text in input.update(cx, |input, _| input.take_pasted()) {
            if let Some(found) = provider_text::pasted_into(field, &text, self.provider_shown()) {
                self.hold_draft(found, true, cx);
                continue;
            }
            input.update(cx, |input, cx| {
                // An address over the `https://` a service set up by hand starts at, not after it.
                if field == Field::Address && is_blank(input.text()) && text.contains("://") { return input.replace_range(0..input.text().len(), text.trim(), cx) }
                input.paste_text(&text, cx)
            });
        }
    }

    fn hold_draft(&mut self, found: Found, here: bool, cx: &mut Context<Self>) {
        let proposal = found.propose(&self.settings.providers, self.provider_shown(), here);
        // A piece pasted into the form of a draft leaves the model it names already.
        let model = proposal.model.or_else(|| self.settings_view.as_ref().filter(|view| view.draft.as_ref().is_some_and(|draft| draft.shown && draft.provider.base_url == proposal.provider.base_url)).map(|view| view.fields.new_model.read(cx).text().to_string())).unwrap_or_default();
        let Some(view) = self.settings_view.as_mut() else { return };
        view.draft = Some(Draft { found, at: proposal.at, provider: proposal.provider, model, shown: false });
        self.show_draft(cx);
    }

    fn show_draft(&mut self, cx: &mut Context<Self>) {
        let Some((provider, model)) = self.settings_view.as_ref().and_then(|view| view.draft.as_ref()).map(|draft| (draft.provider.clone(), draft.model.clone())) else { return };
        let fields = ProviderFields::new(&provider, cx);
        fields.new_model.update(cx, |input, cx| input.set_text(&model, cx));
        let Some(view) = self.settings_view.as_mut() else { return };
        (view.protocol, view.fields) = (provider.protocol, fields);
        if let Some(draft) = view.draft.as_mut() { draft.shown = true }
        cx.notify();
    }

    /// Another service is looked at: the draft waits in the list as its form has it.
    pub(crate) fn leave_draft(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.settings_view.as_mut() else { return };
        let model = view.fields.new_model.read(cx).text().to_string();
        if let Some(draft) = view.draft.as_mut().filter(|draft| draft.shown) { (draft.shown, draft.model) = (false, model) }
    }

    /// Whether the form on show is the draft's.
    pub(crate) fn draft_shown(&self) -> bool {
        self.settings_view.as_ref().and_then(|view| view.draft.as_ref()).is_some_and(|draft| draft.shown)
    }

    /// The place in the list of the service the draft is of; `None` when it is one more, or there is none.
    pub(crate) fn draft_place(&self) -> Option<usize> {
        let at = self.settings_view.as_ref()?.draft.as_ref()?.at.as_ref()?;
        self.settings.providers.iter().position(|provider| provider.id == *at)
    }

    /// The service whose form is on show: the draft, else the one of the settings.
    pub(crate) fn provider_shown(&self) -> Option<&Provider> {
        let view = self.settings_view.as_ref()?;
        view.draft.as_ref().filter(|draft| draft.shown).map(|draft| &draft.provider).or_else(|| self.settings.providers.get(view.provider()))
    }

    /// The form of the draft changed.
    pub(crate) fn set_draft(&mut self, provider: Provider) {
        if let Some(draft) = self.settings_view.as_mut().and_then(|view| view.draft.as_mut()) { draft.provider = provider }
    }

    /// The draft into the settings, and then asked, as 测试 asks: the model named, which goes into the service's list once
    /// it answers, else the first of the list. Nothing was sent anywhere before this.
    fn save_draft(&mut self, cx: &mut Context<Self>) {
        self.leave_draft(cx);
        let place = self.draft_place();
        let Some(draft) = self.settings_view.as_mut().and_then(|view| view.draft.take_if(|draft| !is_blank(&draft.provider.base_url))) else { return self.show_draft(cx) };
        let pasted = draft.provider;
        let index = match place.and_then(|at| self.settings.providers.get_mut(at).map(|saved| (at, saved))) {
            Some((at, saved)) => {
                if (saved.protocol, &saved.base_url) != (pasted.protocol, &pasted.base_url) { saved.models.iter_mut().for_each(|model| model.told = 0) }
                (saved.name, saved.protocol, saved.base_url, saved.api_key, saved.proxy) = (pasted.name, pasted.protocol, pasted.base_url, pasted.api_key, pasted.proxy);
                at
            }
            None => self.settings.add_provider(pasted),
        };
        self.save_settings(cx);
        self.show_provider(index, cx);
        let Some(provider) = self.settings.providers.get(index) else { return };
        // By itself only with the key that was pasted: one from the environment is not sent to an address out of a text.
        let (keyed, model) = (!provider.api_key.trim().is_empty(), draft.model.trim().to_string());
        let first = if model.is_empty() { provider.models.iter().position(|model| model.speaks()) } else { provider.models.iter().position(|held| held.model == model) };
        if let Some(first) = first {
            if keyed { self.test_model(first, cx) }
        } else if !model.is_empty() {
            self.set_new_model_text(&model, cx);
            // One that draws is added without being asked, as from the box itself.
            if wisp_core::imagegen::KIND == wisp_core::provider::guessed_kind(&model) { self.add_model(cx) } else if keyed { self.try_new_model(true, cx) }
        }
    }

    /// A model that was said yes to when its service was saved, and has answered: into the service's list. Its id.
    pub(crate) fn take_in_model(&mut self, provider: &Provider, model: &Model, cx: &mut Context<Self>) -> Option<String> {
        let index = self.settings.providers.iter().position(|held| held.id == provider.id)?;
        if let Some(held) = self.settings.providers[index].models.iter().find(|held| held.model == model.model) { return Some(held.id.clone()) }
        let id = self.settings.add_model_with_kind(index, &model.model, Some(&model.kind))?;
        self.save_settings(cx);
        if let Some(view) = self.settings_view.as_ref().filter(|view| !view.draft.as_ref().is_some_and(|draft| draft.shown) && view.provider() == index) {
            view.fields.new_model.update(cx, |input, cx| if input.text().trim() == model.model { input.set_text("", cx) });
        }
        Some(id)
    }

    // ---- drawing

    /// The draft's own row in the list, when it is one more service.
    pub(crate) fn draft_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let draft = self.settings_view.as_ref()?.draft.as_ref()?;
        if self.draft_place().is_some() { return None }
        Some(
            div()
                .id("provider-draft")
                .flex()
                .items_center()
                .gap(px(10.))
                .w_full()
                .px(px(10.))
                .py(px(8.))
                .rounded(px(9.))
                .cursor_pointer()
                .when(draft.shown, |d| d.bg(Theme::pressed()))
                .when(!draft.shown, |d| d.hover(|s| s.bg(Theme::hover())))
                .on_click(self.on(Cmd::ProviderDraft(Do::Show), cx))
                .child(provider_tile(&draft.provider.preset, 32.))
                .child(div().flex().flex_col().flex_1().min_w_0().gap(px(1.)).child(div().truncate().font_weight(FontWeight::MEDIUM).child(title(&draft.provider))).child(div().truncate().text_size(text_px(12.)).text_color(theme::status_colors("uncertain").0).child(t("粘贴的配置，未保存"))))
                .into_any_element(),
        )
    }

    /// The right of 模型 while the draft is on show: what was read and what was not, the form it fills in, and under it
    /// the two things to do with it.
    pub(crate) fn draft_detail(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((view, draft)) = self.settings_view.as_ref().and_then(|view| view.draft.as_ref().map(|draft| (view, draft))) else { return div().into_any_element() };
        let provider = &draft.provider;
        let saved = self.draft_place().and_then(|at| self.settings.providers.get(at));
        let typed = view.fields.new_model.read(cx).text().trim().to_string();
        let warn = theme::status_colors("uncertain").0;
        let line = |text: String, color: Hsla| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(color).child(text);
        let said = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .mx(px(16.))
            .mb(px(12.))
            .px(px(12.))
            .py(px(9.))
            .rounded(px(9.))
            .bg(Theme::bg_sunken())
            .child(line(tf!("从粘贴的内容里认出了：{}。核对后保存才生效。", "Read from what you pasted: {}. Nothing takes effect until you save.", read_out(&draft.found)), Theme::text()))
            .children(doubts(draft, provider, saved, &typed).into_iter().map(|said| line(said, warn)));

        let models: Vec<&str> = provider.models.iter().map(|model| model.model.as_str()).collect();
        let comma = if crate::i18n::is_english() { ", " } else { "、" };
        let about = if models.is_empty() { None } else if saved.is_some() { Some(tf!("已有 {}", "Already has {}", models.join(comma))) } else { Some(tf!("会带上 {}", "Comes with {}", models.join(comma))) };
        let model = row(t("模型"), about.map(SharedString::from), div().w(px(INPUT_W - 40.)).child(ui::field(&view.fields.new_model, window, cx)));

        let ready = !is_blank(&provider.base_url);
        let asked = (!typed.is_empty()).then(|| typed.clone()).or_else(|| provider.models.iter().find(|model| model.speaks()).map(|model| model.model.clone())).filter(|_| ready && !provider.api_key.trim().is_empty());
        let next = match &asked {
            _ if !ready => t("还缺服务地址，填上才能保存。").to_string(),
            Some(model) if !models.contains(&model.as_str()) => tf!("保存后用 {model} 测试一次连接，通过就添加它。", "Saving tests the connection with {model} once and adds it if it answers."),
            Some(model) => tf!("保存后用 {model} 测试一次连接。", "Saving tests the connection with {model} once."),
            None => String::new(),
        };
        let save = ui::primary_button("provider-draft-save", if asked.is_some() { t("保存并测试") } else { t("保存") }).h(text_px(28.)).when(!ready, |d| d.opacity(0.5).cursor_default()).when(ready, |d| d.on_click(self.on(Cmd::ProviderDraft(Do::Save), cx)));
        let foot = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .border_t_1()
            .border_color(Theme::line())
            .child(div().flex_1().min_w_0().text_size(text_px(12.)).line_height(text_px(17.)).text_color(if ready { Theme::text_tertiary() } else { warn }).child(next))
            .child(button("provider-draft-drop", t("放弃")).on_click(self.on(Cmd::ProviderDraft(Do::Drop), cx)))
            .child(save);
        let key_said = if provider.api_key.trim().is_empty() { None } else { Some(t("还没有保存。")) };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(provider_head(&Provider { name: title(provider), ..provider.clone() }))
            .child(said)
            .children(self.provider_rows(provider, key_said, window, cx).into_iter().chain([model]).map(|row| row.border_t_1().border_color(Theme::line())))
            .child(foot)
            .into_any_element()
    }
}

/// The draft's name: one without an address yet is the pasted configuration.
fn title(provider: &Provider) -> String {
    if provider.name.trim().is_empty() && provider.preset.is_empty() && is_blank(&provider.base_url) { t("粘贴的配置").into() } else { provider.title() }
}

/// What was read, by name. The address and the interface can be read in the form; the key is said to be there and no more.
fn read_out(found: &Found) -> String {
    let service = found.service.filter(|_| found.address.is_none()).map(|service| tf!("服务商 {}", "provider {}", t(service.name)));
    let interface = found.protocol.map(|protocol| tf!("接口 {}", "interface {}", protocol_name(protocol)));
    let model = found.model.as_ref().map(|model| tf!("模型 {model}", "model {model}"));
    let named = [service, interface, found.address.as_ref().map(|_| t("服务地址").to_string()), found.key.as_ref().map(|_| "API Key".to_string()), model];
    named.into_iter().flatten().collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" })
}

/// What the person should look at before saving: what is not there, what was guessed, what was passed over, and what
/// saving takes the place of. As the form is now, so a line goes when it is seen to.
fn doubts(draft: &Draft, provider: &Provider, saved: Option<&Provider>, typed: &str) -> Vec<String> {
    let found = &draft.found;
    let comma = if crate::i18n::is_english() { ", " } else { "、" };
    let missing: Vec<&str> = [(is_blank(&provider.base_url), t("服务地址")), (provider.api_key.trim().is_empty(), "API Key"), (typed.is_empty() && !provider.models.iter().any(|model| model.speaks()), t("模型"))].into_iter().filter(|(missing, _)| *missing).map(|(_, name)| name).collect();
    let mut said = vec![];
    if !missing.is_empty() { said.push(tf!("没有认出：{}，请自己填上。", "Not found: {}. Please fill it in.", missing.join(comma))) }
    if found.protocol.is_none() && found.service.is_none() && provider.protocol == Protocol::OpenAI && !is_blank(&provider.base_url) { said.push(t("内容里没有写是哪种接口，先按「OpenAI 兼容」填的。").into()) }
    if found.completed && found.address.as_deref() == Some(provider.base_url.trim()) { said.push(t("给的地址只有主机名，末尾的 /v1 是补上的。").into()) }
    if found.more_keys > 0 { said.push(tf!("里面有 {} 个不同的 Key，只用了一个。", "It holds {} different keys; only one is used.", found.more_keys + 1)) }
    if found.more_addresses > 0 { said.push(tf!("里面有 {} 个不同的地址，只用了一个。", "It holds {} different addresses; only one is used.", found.more_addresses + 1)) }
    if let Some(saved) = saved {
        let (old, new) = (saved.api_key.trim(), provider.api_key.trim());
        if !old.is_empty() && old != new { said.push(tf!("「{}」已经有 API Key，保存后换成这一个。", "“{}” already has an API key; saving replaces it.", saved.title())) }
        if !old.is_empty() && saved.base_url.trim() != provider.base_url.trim() { said.push(tf!("保存后，「{}」的服务地址从 {} 换成上面这个。", "Saving changes the address of “{}” from {} to this one.", saved.title(), saved.base_url.trim())) }
    }
    said
}
