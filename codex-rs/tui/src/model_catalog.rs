use codex_model_provider_info::ModelProviderInfo;
use codex_models_manager::collaboration_mode_presets::CollaborationModesConfig;
use codex_models_manager::collaboration_mode_presets::builtin_collaboration_mode_presets;
use codex_models_manager::model_info::configured_model_info_from_slug;
use codex_protocol::config_types::CollaborationModeMask;
use codex_protocol::openai_models::ModelPreset;
use std::convert::Infallible;

use crate::legacy_core::config::Config;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ModelPickerEntry {
    pub(crate) preset: ModelPreset,
    pub(crate) provider_id: String,
    pub(crate) provider_name: String,
    pub(crate) label: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ModelCatalog {
    models: Vec<ModelPreset>,
    picker_models: Vec<ModelPickerEntry>,
    collaboration_modes_config: CollaborationModesConfig,
}

impl ModelCatalog {
    pub(crate) fn new(
        models: Vec<ModelPreset>,
        config: &Config,
        collaboration_modes_config: CollaborationModesConfig,
    ) -> Self {
        Self {
            picker_models: build_picker_models(config, &models),
            models,
            collaboration_modes_config,
        }
    }

    pub(crate) fn try_list_models(&self) -> Result<Vec<ModelPreset>, Infallible> {
        Ok(self.models.clone())
    }

    pub(crate) fn try_list_picker_models(&self) -> Result<Vec<ModelPickerEntry>, Infallible> {
        Ok(self.picker_models.clone())
    }

    pub(crate) fn list_collaboration_modes(&self) -> Vec<CollaborationModeMask> {
        builtin_collaboration_mode_presets(self.collaboration_modes_config)
    }
}

fn build_picker_models(config: &Config, active_models: &[ModelPreset]) -> Vec<ModelPickerEntry> {
    let mut entries = provider_picker_entries(
        config.model_provider_id.as_str(),
        &config.model_provider,
        active_models,
    );

    let mut other_provider_ids = config.model_providers.keys().cloned().collect::<Vec<_>>();
    other_provider_ids.sort();

    for provider_id in other_provider_ids {
        if provider_id == config.model_provider_id {
            continue;
        }
        let Some(provider) = config.model_providers.get(&provider_id) else {
            continue;
        };
        entries.extend(provider_picker_entries(
            provider_id.as_str(),
            provider,
            &configured_provider_presets(provider),
        ));
    }

    let mut label_counts = std::collections::HashMap::<String, usize>::new();
    for entry in &entries {
        *label_counts.entry(entry.preset.model.clone()).or_default() += 1;
    }
    for entry in &mut entries {
        if label_counts
            .get(&entry.preset.model)
            .copied()
            .unwrap_or_default()
            > 1
        {
            entry.label = format!("{} ({})", entry.preset.model, entry.provider_name);
        }
    }

    entries
}

fn provider_picker_entries(
    provider_id: &str,
    provider: &ModelProviderInfo,
    presets: &[ModelPreset],
) -> Vec<ModelPickerEntry> {
    let provider_name = provider.name.clone();
    presets
        .iter()
        .filter(|preset| preset.show_in_picker)
        .cloned()
        .map(|preset| ModelPickerEntry {
            label: preset.model.clone(),
            preset,
            provider_id: provider_id.to_string(),
            provider_name: provider_name.clone(),
        })
        .collect()
}

fn configured_provider_presets(provider: &ModelProviderInfo) -> Vec<ModelPreset> {
    provider
        .resolved_model_slugs()
        .unwrap_or_default()
        .into_iter()
        .map(|slug| {
            let mut preset = ModelPreset::from(configured_model_info_from_slug(slug.as_str()));
            preset.show_in_picker = true;
            preset
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy_core::config::ConfigBuilder;
    use pretty_assertions::assert_eq;

    #[tokio::test]
    async fn list_collaboration_modes_matches_core_presets() {
        let collaboration_modes_config = CollaborationModesConfig {
            default_mode_request_user_input: true,
        };
        let codex_home = tempfile::tempdir().expect("tempdir");
        let config = ConfigBuilder::default()
            .codex_home(codex_home.path().to_path_buf())
            .build()
            .await
            .expect("build config");
        let catalog = ModelCatalog::new(Vec::new(), &config, collaboration_modes_config);

        assert_eq!(
            catalog.list_collaboration_modes(),
            builtin_collaboration_mode_presets(collaboration_modes_config)
        );
    }
}
