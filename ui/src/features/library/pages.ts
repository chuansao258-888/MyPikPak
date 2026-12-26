/** PERF-R9-02: the page stays out of the first-paint graph, the job store does not. */
export const loadLibraryPage = () => import("./LibraryPage").then(({ LibraryPage }) => ({ LibraryPage }));
export const loadScrapePage = () => import("./scrapePage/ScrapePage").then(({ ScrapePage }) => ({ ScrapePage }));
