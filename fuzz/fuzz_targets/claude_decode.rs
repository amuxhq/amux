//! Any line from headless Claude, or to it: the tolerant decoders return a
//! value or an error, never panic.

#![no_main]

use claude_protocol::stream;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|line: &[u8]| {
    let _ = stream::decode(line);
    let _ = stream::decode_input(line);
});
