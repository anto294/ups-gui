//! What a server answers, whatever it is: the reading ends in values or in an error, and every text
//! the icon and the windows make of the values is made without a panic. It answers as the one of this
//! computer, which is asked who watches the UPS too.

#![no_main]

use libfuzzer_sys::fuzz_target;
use ups_gui_core::{db, nut};

fuzz_target!(|answers: &[u8]| {
    let mut reader = answers;
    let Ok(mut reading) = nut::query(&mut reader, &mut std::io::sink(), "localhost", "") else {
        return;
    };
    db::complete(&mut reading.data, "");
    let data = &reading.data;
    let _ = data.level();
    let _ = data.status_text();
    let _ = data.plain_state();
    let _ = data.model();
    let _ = data.summary();
    let _ = data.detail_lines(true);
    let _ = data.detail_lines(false);
    let _ = data.charge_percent();
    let _ = db::candidates(data);
});
