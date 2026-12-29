/// The description of its hardware a machine starts with (Devicetree
/// Specification 0.4, "Flattened Devicetree Format").
#[derive(Debug, Default)]
pub struct Tree {
    body: Vec<u8>,
    names: Vec<u8>,
    depth: usize,
}

const MAGIC: u32 = 0xd00d_feed;
const BEGIN: u32 = 1;
const END: u32 = 2;
const PROPERTY: u32 = 3;
const FINISH: u32 = 9;
const HEADER: usize = 40;
/// The empty list of reserved memory between the header and the rest.
const RESERVED: usize = 16;

impl Tree {
    /// A node called `name`, holding what `fill` puts in it.
    pub fn node(&mut self, name: &str, fill: impl FnOnce(&mut Self)) {
        self.number(BEGIN);
        self.text(name);
        self.depth += 1;
        fill(self);
        self.depth -= 1;
        self.number(END);
    }

    pub fn bytes(&mut self, name: &str, value: &[u8]) {
        assert!(self.depth > 0, "a property is in a node");
        let at = self.names.len();
        self.names.extend_from_slice(name.as_bytes());
        self.names.push(0);
        self.number(PROPERTY);
        self.number(value.len() as u32);
        self.number(at as u32);
        self.body.extend_from_slice(value);
        self.pad();
    }

    pub fn numbers(&mut self, name: &str, values: &[u32]) {
        let bytes: Vec<u8> = values.iter().flat_map(|one| one.to_be_bytes()).collect();
        self.bytes(name, &bytes);
    }

    pub fn longs(&mut self, name: &str, values: &[u64]) {
        let bytes: Vec<u8> = values.iter().flat_map(|one| one.to_be_bytes()).collect();
        self.bytes(name, &bytes);
    }

    /// Texts, each with an end.
    pub fn texts(&mut self, name: &str, values: &[&str]) {
        let bytes: Vec<u8> = values
            .iter()
            .flat_map(|one| one.bytes().chain([0]))
            .collect();
        self.bytes(name, &bytes);
    }

    pub fn finish(mut self) -> Vec<u8> {
        assert_eq!(self.depth, 0);
        self.number(FINISH);
        let body = HEADER + RESERVED;
        let names = body + self.body.len();
        let whole = names + self.names.len();
        let mut all = Vec::with_capacity(whole);
        for number in [
            MAGIC,
            whole as u32,
            body as u32,
            names as u32,
            HEADER as u32,
            17,
            16,
            0,
            self.names.len() as u32,
            self.body.len() as u32,
        ] {
            all.extend_from_slice(&number.to_be_bytes());
        }
        all.extend_from_slice(&[0; RESERVED]);
        all.extend_from_slice(&self.body);
        all.extend_from_slice(&self.names);
        assert_eq!(all.len(), whole);
        all
    }

    fn number(&mut self, value: u32) {
        self.body.extend_from_slice(&value.to_be_bytes());
    }

    fn text(&mut self, text: &str) {
        self.body.extend_from_slice(text.as_bytes());
        self.body.push(0);
        self.pad();
    }

    fn pad(&mut self) {
        self.body.resize(self.body.len().next_multiple_of(4), 0);
    }
}
