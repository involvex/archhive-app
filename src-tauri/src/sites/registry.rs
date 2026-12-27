use crate::models::SiteInfo;
use crate::sites::adapters::{
    camgirlfinder::CamgirlfinderAdapter, camsfinder::CamsFinderAdapter,
    chaturbate::ChaturbateAdapter, custom::CustomUrlAdapter, eporner::EpornerAdapter,
    generic_ytdlp::GenericYtDlpAdapter, reddit::RedditAdapter, redgifs::RedgifsAdapter,
    stripchat::StripchatAdapter, thothub::ThotHubAdapter, PornhubAdapter, XHamsterAdapter,
    XVideosAdapter, XnxxAdapter, YouPornAdapter,
};
use crate::sites::SiteAdapter;
use std::sync::Arc;

pub struct SiteRegistry {
    adapters: Vec<Arc<dyn SiteAdapter>>,
}

impl SiteRegistry {
    pub fn new() -> Self {
        let adapters: Vec<Arc<dyn SiteAdapter>> = vec![
            Arc::new(ChaturbateAdapter),
            Arc::new(StripchatAdapter),
            Arc::new(CamsFinderAdapter),
            Arc::new(CamgirlfinderAdapter),
            Arc::new(ThotHubAdapter),
            Arc::new(EpornerAdapter),
            Arc::new(PornhubAdapter),
            Arc::new(YouPornAdapter),
            Arc::new(XnxxAdapter),
            Arc::new(XHamsterAdapter),
            Arc::new(XVideosAdapter),
            Arc::new(RedditAdapter),
            Arc::new(RedgifsAdapter),
            Arc::new(CustomUrlAdapter),
            Arc::new(GenericYtDlpAdapter::youtube()),
            Arc::new(GenericYtDlpAdapter::tiktok()),
            Arc::new(GenericYtDlpAdapter::instagram()),
            Arc::new(GenericYtDlpAdapter::twitter()),
            Arc::new(GenericYtDlpAdapter::thisvid()),
        ];
        Self { adapters }
    }

    pub fn list(&self) -> Vec<SiteInfo> {
        self.adapters
            .iter()
            .map(|a| SiteInfo {
                id: a.id().to_string(),
                display_name: a.display_name().to_string(),
                base_url: a.base_url().to_string(),
                supported_kinds: a.supported_kinds(),
                requires_cookies: a.requires_cookies(),
                browse_options: a.browse_options(),
            })
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn SiteAdapter>> {
        self.adapters.iter().find(|a| a.id() == id).cloned()
    }

    pub fn detect(&self, url: &str) -> Option<String> {
        let lower = url.to_lowercase();
        if lower.contains("youporn.com") {
            return Some("youporn".to_string());
        }
        if lower.contains("xnxx.com") {
            return Some("xnxx".to_string());
        }
        if lower.contains("instagram.com") {
            return Some("instagram".to_string());
        }
        if lower.contains("thethothub.com") || lower.contains("thothub.to") {
            return Some("thothub".to_string());
        }
        if lower.contains("youtube.com") || lower.contains("youtu.be") {
            return Some("youtube".to_string());
        }
        if lower.contains("tiktok.com") {
            return Some("tiktok".to_string());
        }
        if lower.contains("twitter.com") || lower.contains("x.com/") || lower.contains("//x.com") {
            return Some("twitter".to_string());
        }
        if lower.contains("reddit.com") || lower.contains("i.redd.it") || lower.contains("redd.it")
        {
            return Some("reddit".to_string());
        }
        if lower.contains("xvideos.com") {
            return Some("xvideos".to_string());
        }
        if lower.contains("xhamster.com") {
            return Some("xhamster".to_string());
        }
        if lower.contains("eporner.com") {
            return Some("eporner".to_string());
        }
        if lower.contains("pornhub.com") {
            return Some("pornhub".to_string());
        }
        if lower.contains("chaturbate.com") {
            return Some("chaturbate".to_string());
        }
        if lower.contains("stripchat.com") {
            return Some("stripchat".to_string());
        }
        if lower.contains("camgirlfinder.net") || lower.contains("camgirlfinder.to") {
            return Some("camgirlfinder".to_string());
        }
        // Host match first: `/model/chaturbate/{name}` would otherwise hit the
        // adapter-id substring loop and resolve as Chaturbate with username "model".
        if lower.contains("camsfinder.com") {
            return Some("camsfinder".to_string());
        }
        for adapter in &self.adapters {
            if lower.contains(&adapter.id().to_lowercase()) {
                return Some(adapter.id().to_string());
            }
        }
        Some("generic_ytdlp".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_adapter_reports_non_empty_base_url() {
        let registry = SiteRegistry::new();
        let sites = registry.list();
        assert!(!sites.is_empty(), "SiteRegistry should register adapters");
        for site in &sites {
            assert!(
                !site.id.trim().is_empty(),
                "adapter missing id: {:?}",
                site.display_name
            );
            assert!(
                !site.display_name.trim().is_empty(),
                "adapter {} missing display_name",
                site.id
            );
            assert!(
                !site.base_url.trim().is_empty(),
                "adapter {} ({}) has empty base_url",
                site.id,
                site.display_name
            );
        }
    }

    #[test]
    fn camsfinder_model_urls_detect_as_camsfinder() {
        let registry = SiteRegistry::new();
        assert_eq!(
            registry
                .detect("https://www.camsfinder.com/model/chaturbate/alice")
                .as_deref(),
            Some("camsfinder")
        );
        assert_eq!(
            registry
                .detect("https://www.camsfinder.com/model/stripchat/Maddie")
                .as_deref(),
            Some("camsfinder")
        );
        assert_eq!(
            registry.detect("https://chaturbate.com/alice/").as_deref(),
            Some("chaturbate")
        );
    }
}
