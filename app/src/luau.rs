// SPDX-License-Identifier: GPL-3.0-or-later
//! Luau, built in. Rules from 4teapo/zed-luau (MIT), grammar in crates/tree-sitter-luau.

use std::{borrow::Cow, sync::Arc};

use futures::FutureExt as _;
use language::{
    LanguageConfig, LanguageQueries, LanguageRegistry, LoadedLanguage, QueryFile, QueryFileContents,
};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "languages/luau"]
struct Rules;

fn queries() -> LanguageQueries {
    LanguageQueries::from_files(Rules::iter().filter_map(|path| {
        let file = path.parse::<QueryFile>().ok()?;
        let text = String::from_utf8(Rules::get(&path)?.data.into_owned()).ok()?;
        Some(QueryFileContents::new(file, Cow::Owned(text)))
    }))
}

pub fn register(languages: &LanguageRegistry) -> anyhow::Result<()> {
    languages.register_native_grammars([("luau", tree_sitter_luau::LANGUAGE)]);
    let config = Rules::get("config.toml").expect("config.toml is embedded");
    let config = LanguageConfig::from_toml(std::str::from_utf8(&config.data)?)?;
    languages.register_language(
        config.name.clone(),
        config.grammar.clone(),
        config.matcher.clone(),
        config.hidden,
        None,
        Arc::new(move || {
            let config = config.clone();
            async move {
                Ok(LoadedLanguage {
                    config,
                    queries: queries(),
                    context_provider: None,
                    toolchain_provider: None,
                    manifest_name: None,
                })
            }
            .boxed()
        }),
    );
    Ok(())
}
