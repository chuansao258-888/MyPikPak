use std::sync::Arc;

use mypikpak_core::library::ports::{
    HttpRequest, HttpResponse, LibraryFuture, ScrapeHttp, Site, StepTime,
};

use super::{SiteBrowser, SitePage};

pub(crate) struct SiteHttp {
    inner: Arc<dyn ScrapeHttp>,
    browser: Arc<SiteBrowser>,
}

impl SiteHttp {
    pub(crate) fn new(inner: Arc<dyn ScrapeHttp>, browser: Arc<SiteBrowser>) -> Self {
        Self { inner, browser }
    }
}

impl ScrapeHttp for SiteHttp {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        if request.site != Site::JavLibrary {
            return self.inner.send(request);
        }
        let browser = Arc::clone(&self.browser);
        Box::pin(async move {
            let SitePage { url, html } = browser.fetch(&request.url).await?;
            let location = (url != request.url).then_some(url);
            Ok(HttpResponse {
                status: 200,
                body: html.into_bytes(),
                location,
            })
        })
    }

    fn ready(&self, site: Site) -> LibraryFuture<'_, ()> {
        if site != Site::JavLibrary {
            return self.inner.ready(site);
        }
        let browser = Arc::clone(&self.browser);
        Box::pin(async move { browser.ready().await })
    }

    fn step<'a>(&'a self, time: StepTime, work: LibraryFuture<'a, ()>) -> LibraryFuture<'a, ()> {
        self.inner.step(time, work)
    }

    fn cover_budget<'a>(&'a self, work: LibraryFuture<'a, ()>) -> LibraryFuture<'a, ()> {
        self.inner.cover_budget(work)
    }
}
