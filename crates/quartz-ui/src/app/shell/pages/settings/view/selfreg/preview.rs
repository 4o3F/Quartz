//! Source-dialog fixture inputs.
use super::*;
impl crate::app::shell::pages::settings::SettingsScreen {
    pub(in crate::app::shell) fn configure_source_draft_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.context.read(cx).clone();

        let name = shell
            .formatter
            .text(crate::format::preview::Msg::SampleFocusPhoneSource.into());
        if let Some(input) = &self.selfreg_inputs.name {
            input.update(cx, |input, cx| input.set_value(name.clone(), window, cx));
        }
        if let Some(input) = &self.selfreg_inputs.rate {
            input.update(cx, |input, cx| input.set_value("6", window, cx));
        }
        if let crate::model::selfreg::settings::SourceDialog::Create(draft) =
            &mut self.selfreg_settings.dialog
        {
            draft.name = name;
            draft.rate = "6".into();
            draft.kinds = vec![
                wire::selfreg::ExternalSignalKind::Start,
                wire::selfreg::ExternalSignalKind::Reserve,
                wire::selfreg::ExternalSignalKind::Report,
            ];
            draft.objects = self
                .selfreg_settings
                .objects
                .iter()
                .skip(1)
                .map(|(id, _)| id.clone())
                .collect();
        }
    }
}
