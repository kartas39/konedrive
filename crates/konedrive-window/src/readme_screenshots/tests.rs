//! The README's screenshots, drawn into `docs/screenshots/`: run by hand for a release
//! (`docs/releasing.md`), with Noto Sans as the system's sans-serif font.

use std::time::Instant;

use super::*;
use crate::window_view::{ISSUES, ONEDRIVE_SETTINGS, STATUS};

#[test]
#[ignore = "writes docs/screenshots/: run by hand for a release, as docs/releasing.md says"]
fn readme_screenshots_are_drawn() {
    // Slint's testing backend, drawing with Skia on the CPU: no display is needed.
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(i_slint_backend_testing::TestingBackendOptions {
        mock_time: true,
        threading: false,
        renderer_name: Some("skia".into()),
    })))
    .expect("the testing backend");
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/screenshots");
    let start = Instant::now();
    for (page, file) in [(STATUS, "status.png"), (ISSUES, "issues.png"), (ONEDRIVE_SETTINGS, "onedrive-settings.png")] {
        let app = example_app(start, page);
        assert_eq!(app.page, page, "the page shown");
        let pixels = draw(&app);
        assert_eq!((pixels.width(), pixels.height()), (WIDTH, HEIGHT));
        write_png(&folder.join(file), &pixels);
    }
}
