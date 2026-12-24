//! Whether a change of the code can go into a running game.
//!
//! New code for a function can. What the game already has in memory can't
//! change: entities hold components with the fields they had, statics have
//! their values, and `main` has run. A patch that changes one of these would
//! read memory wrongly, so such a change needs a restart.

use std::collections::{BTreeMap, BTreeSet};

use quote::ToTokens;
use syn::visit::{self, Visit};

/// What a change means for the game that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Nothing that runs is different: a comment, or how it is laid out.
    None,
    /// The functions that are different can go in. With the names of those
    /// that ran at the start and won't run again.
    Patch {
        /// Functions given to `Game::setup` and the like.
        ran_already: Vec<String>,
    },
    /// The game has to start again, and why.
    Restart(String),
    /// It isn't Rust as it stands: the compiler says what is wrong with it.
    Broken,
}

/// All of a project's code, by file.
#[derive(Debug, Clone, Default)]
pub struct Code {
    /// Things that a running game can't have changed: a sentence that names
    /// each, by where it is, and its text.
    fixed: BTreeMap<String, (String, String)>,
    /// The values of constants, whose use in a type matters.
    constants: BTreeMap<String, String>,
    functions: BTreeMap<String, String>,
    /// Names that the types mention, for array lengths.
    in_types: BTreeSet<String>,
    /// Statics that hold something the game changes. New code comes with
    /// statics of its own, which would start over.
    holding: BTreeSet<String>,
    /// The names given to `setup`.
    at_start: BTreeSet<String>,
}

impl Code {
    /// Reads all `files`: their names and texts. `None` if one of them can't
    /// be parsed.
    pub fn read<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<Self> {
        let mut code = Self::default();
        for (name, text) in files {
            let file = syn::parse_file(text).ok()?;
            let mut reader = Reader {
                code: &mut code,
                place: vec![name.to_string()],
                counts: BTreeMap::new(),
            };
            reader.visit_file(&file);
        }
        Some(code)
    }

    /// What it takes to get from the code that runs to `new`.
    pub fn change(&self, new: &Self) -> Change {
        for (key, (what, text)) in &self.fixed {
            // One that is gone or renamed is used by nothing new.
            if new.fixed.get(key).is_some_and(|(_, now)| now != text) {
                return Change::Restart(what.clone());
            }
        }
        for (key, value) in &self.constants {
            let name = key.rsplit("::").next().unwrap_or(key);
            if self.in_types.contains(name) && new.constants.get(key).is_some_and(|now| now != value) {
                return Change::Restart(format!("`{name}` changed, which is part of a type"));
            }
        }
        // A static or a call of a macro that wasn't there may have to run at
        // the start; a new type or function is only used by new code.
        let begun = |(key, (what, _)): (&String, &(String, String))| {
            (key.contains("static ") && !self.fixed.contains_key(key)).then(|| what.clone())
        };
        if let Some(what) = new.fixed.iter().find_map(begun) {
            return Change::Restart(what);
        }
        if self.functions == new.functions && self.constants == new.constants {
            return Change::None;
        }
        if let Some(name) = self.holding.iter().next() {
            let what = format!("`{name}` is a static that holds something, which new code would begin anew");
            return Change::Restart(what);
        }
        let changed = |key: &&String| self.functions.get(*key) != new.functions.get(*key);
        let names = new.functions.keys().filter(changed);
        let names = names.map(|key| key.rsplit("::").next().unwrap_or(key).trim_start_matches("fn "));
        let ran_already = names.filter(|name| new.at_start.contains(*name)).map(str::to_string);
        Change::Patch {
            ran_already: ran_already.collect(),
        }
    }

    /// `new` runs from now on. What the game may still have in memory stays
    /// known: a type that went and comes back has to be as it was.
    pub fn replace(&mut self, new: Self) {
        let mut fixed = std::mem::take(&mut self.fixed);
        fixed.extend(new.fixed.clone());
        *self = Self { fixed, ..new };
    }
}

struct Reader<'a> {
    code: &'a mut Code,
    place: Vec<String>,
    /// How many of a name there were at a place: blocks of `impl` for one
    /// type, calls of one macro.
    counts: BTreeMap<String, usize>,
}

impl Reader<'_> {
    fn key(&mut self, kind: &str, name: &str) -> String {
        let key = format!("{}::{kind} {name}", self.place.join("::"));
        let count = self.counts.entry(key.clone()).or_default();
        *count += 1;
        if *count > 1 {
            // Before the name, which is what follows the last `::`.
            return format!("{}#{count}::{kind} {name}", self.place.join("::"));
        }
        key
    }

    fn fixed(&mut self, kind: &str, name: &str, what: String, text: &impl ToTokens) {
        let key = self.key(kind, name);
        self.code.fixed.insert(key, (what, plain(text)));
    }

    fn a_type(&mut self, name: &syn::Ident, what: &str, item: &impl ToTokens) {
        words(item.to_token_stream(), &mut self.code.in_types);
        self.fixed("type", &name.to_string(), format!("{what} of `{name}` changed"), item);
    }

    fn function(&mut self, sig: &syn::Signature, item: &impl ToTokens, block: &syn::Block) {
        let name = sig.ident.to_string();
        let mut words_of = BTreeSet::new();
        words(sig.to_token_stream(), &mut words_of);
        if name == "main" || words_of.contains("Game") {
            starts(block, &mut self.code.at_start);
            let what = format!("`{name}` changed, which puts the game together and has already run");
            self.fixed("fn", &name, what, item);
        } else {
            let key = self.key("fn", &name);
            self.code.functions.insert(key, plain(item));
        }
        self.place.push(name);
        visit::visit_block(self, block);
        self.place.pop();
    }
}

impl<'ast> Visit<'ast> for Reader<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        // Tests aren't part of the game.
        if item.attrs.iter().any(|a| plain(a).contains("cfg (test)")) {
            return;
        }
        self.place.push(item.ident.to_string());
        visit::visit_item_mod(self, item);
        self.place.pop();
    }

    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        self.a_type(&item.ident, "the fields", item);
    }

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        self.a_type(&item.ident, "the variants", item);
    }

    fn visit_item_union(&mut self, item: &'ast syn::ItemUnion) {
        self.a_type(&item.ident, "the fields", item);
    }

    fn visit_item_type(&mut self, item: &'ast syn::ItemType) {
        self.a_type(&item.ident, "the meaning", item);
    }

    fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
        self.a_type(&item.ident, "the functions", item);
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        let what = format!("the static `{}` changed, which already has its value", item.ident);
        if !matches!(item.mutability, syn::StaticMutability::None) || !is_plain(&item.ty) {
            self.code.holding.insert(item.ident.to_string());
        }
        self.fixed("static", &item.ident.to_string(), what, item);
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        let key = self.key("const", &item.ident.to_string());
        let name = key.replace("::const ", "::");
        self.code.constants.insert(name, plain(item));
    }

    fn visit_item_macro(&mut self, item: &'ast syn::ItemMacro) {
        let name = item
            .ident
            .as_ref()
            .map_or_else(|| plain(&item.mac.path), ToString::to_string);
        // One that is only defined changes the functions that use it, whose
        // text stays the same; one that is called may make a static.
        let kind = if item.ident.is_some() { "macro" } else { "static macro" };
        if name == "thread_local" || name.ends_with(":: thread_local") {
            self.code.holding.insert("thread_local!".into());
        }
        self.fixed(
            kind,
            &name,
            format!("the macro `{name}!` or a call of it changed"),
            item,
        );
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        let of = item.trait_.as_ref().map(|(_, path, _)| format!("{} for ", plain(path)));
        let key = self.key("impl", &format!("{}{}", of.unwrap_or_default(), plain(&item.self_ty)));
        self.place
            .push(key.rsplit("::").next().unwrap_or(&key).replace("::", "."));
        visit::visit_item_impl(self, item);
        self.place.pop();
    }

    fn visit_impl_item_const(&mut self, item: &'ast syn::ImplItemConst) {
        let key = self.key("const", &item.ident.to_string()).replace("::const ", "::");
        self.code.constants.insert(key, plain(item));
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.function(&item.sig, item, &item.block);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.function(&item.sig, item, &item.block);
    }
}

/// Whether nothing can change what a static of type `ty` holds: numbers and
/// text, and lists of them.
fn is_plain(ty: &syn::Type) -> bool {
    match ty {
        syn::Type::Path(path) => path.path.get_ident().is_some_and(|name| {
            let name = name.to_string();
            let number = name
                .strip_prefix(['u', 'i', 'f'])
                .is_some_and(|rest| rest == "size" || rest.parse::<u8>().is_ok());
            number || ["bool", "char", "str"].contains(&name.as_str())
        }),
        syn::Type::Reference(of) => of.mutability.is_none() && is_plain(&of.elem),
        syn::Type::Array(of) => is_plain(&of.elem),
        syn::Type::Slice(of) => is_plain(&of.elem),
        syn::Type::Tuple(of) => of.elems.iter().all(is_plain),
        _ => false,
    }
}

/// The text of `item` without comments, which are attributes to the parser
/// if they are documentation.
fn plain(item: &impl ToTokens) -> String {
    without_docs(item.to_token_stream()).to_string()
}

fn without_docs(tokens: proc_macro2::TokenStream) -> proc_macro2::TokenStream {
    use proc_macro2::{Group, TokenTree};
    let mut out = Vec::<TokenTree>::new();
    for token in tokens {
        let TokenTree::Group(group) = &token else {
            out.push(token);
            continue;
        };
        let is_doc = group
            .stream()
            .into_iter()
            .next()
            .is_some_and(|t| t.to_string() == "doc");
        if is_doc && out.last().is_some_and(|t| t.to_string() == "#") {
            out.pop();
            continue;
        }
        let inner = Group::new(group.delimiter(), without_docs(group.stream()));
        out.push(TokenTree::Group(inner));
    }
    out.into_iter().collect()
}

/// Every name in `tokens`.
fn words(tokens: proc_macro2::TokenStream, into: &mut BTreeSet<String>) {
    for token in tokens {
        match token {
            proc_macro2::TokenTree::Group(group) => words(group.stream(), into),
            proc_macro2::TokenTree::Ident(name) => {
                into.insert(name.to_string());
            }
            _ => {}
        }
    }
}

/// The names of the functions that `block` hands to `setup` and the like.
fn starts(block: &syn::Block, into: &mut BTreeSet<String>) {
    struct Calls<'a>(&'a mut BTreeSet<String>);
    impl<'ast> Visit<'ast> for Calls<'_> {
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            if ["setup", "run_with", "startup"].iter().any(|name| call.method == name) {
                for arg in &call.args {
                    if let syn::Expr::Path(path) = arg {
                        self.0.extend(path.path.segments.last().map(|s| s.ident.to_string()));
                    }
                }
            }
            visit::visit_expr_method_call(self, call);
        }
    }
    Calls(into).visit_block(block);
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = "
        const SPEED: f32 = 5.0;
        const SEATS: usize = 4;
        static NAMES: [&str; 2] = [\"Ann\", \"Bo\"];
        #[derive(Component)]
        struct Crab { size: f32 }
        struct Boat { crabs: [u8; SEATS] }
        impl Crab { fn grow(&mut self) { self.size += 1.0; } }
        fn game() -> Game { Game::new().setup(setup).sim_system(walk) }
        fn setup(ctx: &mut Ctx) { ctx.world.spawn((Crab { size: 1.0 },)); }
        fn walk(ctx: &mut Ctx) { ctx.go(SPEED * 2.0); }
        fn main() { game().run(); }";

    fn change(from: &str, to: &str) -> Change {
        assert!(GAME.contains(from), "{from}");
        let read = |text: &str| Code::read([("src/main.rs", text)]).unwrap();
        read(GAME).change(&read(&GAME.replace(from, to)))
    }

    #[test]
    fn code_in_functions_can_go_into_the_running_game() {
        let patch = Change::Patch { ran_already: vec![] };
        for (from, to) in [
            ("* 2.0", "* 3.0"),
            ("SPEED: f32 = 5.0", "SPEED: f32 = 6.0"),
            ("+= 1.0", "-= 1.0"),
            ("fn walk", "struct New(u8); fn helper() {} fn walk"),
        ] {
            assert_eq!(change(from, to), patch, "{to}");
        }
        assert_eq!(change("struct Crab", "/// A crab. \n struct Crab"), Change::None);
    }

    #[test]
    fn what_the_game_has_in_memory_needs_a_restart_that_names_it() {
        for (from, to, named) in [
            ("size: f32 }\n", "size: f32, age: u8 }\n", "the fields of `Crab`"),
            ("SEATS: usize = 4", "SEATS: usize = 5", "`SEATS`"),
            ("\"Bo\"", "\"Cy\"", "static `NAMES`"),
            (".sim_system(walk)", ".system(walk)", "`game`"),
            ("game().run();", "game().title(\"x\").run();", "`main`"),
            ("fn walk", "static B: u8 = 1; fn walk", "static `B`"),
        ] {
            let Change::Restart(why) = change(from, to) else {
                panic!("{to} was patched");
            };
            assert!(why.contains(named), "{why}");
        }
    }

    #[test]
    fn a_static_that_holds_something_would_begin_anew() {
        for holds in [
            "static HITS: AtomicU32 = AtomicU32::new(0);",
            "thread_local! { static A: u8 = 1; }",
        ] {
            let read = |speed: &str| Code::read([("a.rs", &*format!("{holds} fn walk() {{ go({speed}) }}"))]).unwrap();
            assert!(matches!(read("1").change(&read("2")), Change::Restart(why) if why.contains("begin anew")));
            assert_eq!(read("1").change(&read("1")), Change::None);
        }
    }

    #[test]
    fn a_change_of_the_setup_says_that_it_has_run() {
        let ran_already = vec!["setup".to_string()];
        assert_eq!(change("{ size: 1.0 }", "{ size: 2.0 }"), Change::Patch { ran_already });
        assert!(Code::read([("a.rs", "fn broken( {")]).is_none());
    }
}
