// Android runs (design §3, phase 1c): not built yet.
//
// Plan: Playwright's `_android` API over ADB drives the app's WebView
// (`device.webView({ pkg: "se.sensnology.rave" })`); cold start is measured
// from `am start -W` to the first rows, with the process killed between
// samples; the same adapter probes as the web runs (metrics.ts). Other
// products are measured in the phone's Chrome, labelled as such.
export {};
