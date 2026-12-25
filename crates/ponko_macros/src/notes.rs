//! What the derives write down of a type for tools (the editor, agents,
//! `ponko schema`): its doc comments as help, where it is in the code, and
//! the `#[field(..)]` of its fields. The shapes themselves come from serde
//! when they are asked for; the names here are serde's, so that the two fit.

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::ext::IdentExt;
use syn::parse::ParseStream;
use syn::{Attribute, Data, DeriveInput, Expr, Fields, LitStr};

/// The kinds of file a field can name.
const ASSETS: [&str; 20] = [
    "image", "sprite", "model", "sound", "prefab", "level", "material", "look", "terrain", "scatter", "skeleton",
    "menu", "theme", "font", "shader", "text", "tilemap", "graph", "light", "timeline",
];
/// What the editor can draw in the level for a field to be dragged by.
const HANDLES: [&str; 4] = ["radius", "point", "points", "box"];

/// The entry of `input` in the engine's list of types. `reflect` is the path
/// of the engine's support for derives.
pub(crate) fn notes(input: &DeriveInput, reflect: &TokenStream2) -> syn::Result<TokenStream2> {
    let container = Serde::of(&input.attrs);
    let ident = &input.ident;
    let name = container.name(&ident.unraw().to_string());
    let help = help(&input.attrs);
    let (mut fields, mut variants) = (TokenStream2::new(), TokenStream2::new());
    match &input.data {
        Data::Struct(data) => {
            let names = container.fields_as.unwrap_or(Case::Same);
            fields = field_notes(&data.fields, names, reflect)?;
        }
        Data::Enum(data) => {
            for variant in &data.variants {
                let serde = Serde::of(&variant.attrs);
                if serde.skip {
                    refuse_fields(&variant.fields, "this variant is never saved")?;
                    continue;
                }
                let as_ = container.fields_as.unwrap_or(Case::Same);
                let name = serde.name(&as_.of_variant(&variant.ident.unraw().to_string()));
                let names = serde.fields_as.or(container.variant_fields_as).unwrap_or(Case::Same);
                let fields = field_notes(&variant.fields, names, reflect)?;
                let help = self::help(&variant.attrs);
                variants.extend(quote!(#reflect::VariantNote { name: #name, help: #help, fields: &[#fields] },));
            }
        }
        Data::Union(_) => {}
    }
    // A generic type is another type for each argument; it is known by its
    // name alone, and its default isn't.
    let (type_name, default) = if input.generics.params.is_empty() {
        (
            quote!(::core::any::type_name::<#ident>),
            quote!(|| {
                #[allow(unused_imports)]
                use #reflect::{HasDefault as _, NoDefault as _};
                (&&#reflect::DefaultOf::<#ident>::NEW).json()
            }),
        )
    } else {
        (quote!(|| ""), quote!(|| ::core::option::Option::None))
    };
    let (file, line) = place(ident.span());
    Ok(quote! {
        #[allow(unused_parens, clippy::all, clippy::pedantic)]
        const _: () = {
            #reflect::submit! {
                #reflect::TypeNotes {
                    type_name: #type_name,
                    name: #name,
                    help: #help,
                    package: ::core::env!("CARGO_PKG_NAME"),
                    file: #file,
                    line: #line,
                    default: #default,
                    fields: &[#fields],
                    variants: &[#variants],
                }
            }
        };
    })
}

/// The file in its package and the line of `span`, for a debug build: a
/// shipped game doesn't tell its file names.
fn place(span: proc_macro2::Span) -> (TokenStream2, u32) {
    let span = span.unwrap();
    let file = span.local_file().map(|file| {
        // The compiler names files from where it runs, the workspace's root.
        let file = std::env::current_dir().map_or_else(|_| file.clone(), |dir| dir.join(&file));
        let package = std::env::var_os("CARGO_MANIFEST_DIR").map(std::path::PathBuf::from);
        let inside = package.and_then(|p| file.strip_prefix(p).map(std::path::Path::to_path_buf).ok());
        inside.map_or_else(String::new, |f| f.to_string_lossy().replace('\\', "/"))
    });
    let line = u32::try_from(span.line()).unwrap_or(0);
    (in_debug(&file.unwrap_or_default()), line)
}

/// `text` in a build with debug assertions, nothing in a release build.
fn in_debug(text: &str) -> TokenStream2 {
    if text.is_empty() {
        return quote!("");
    }
    quote!(if ::core::cfg!(debug_assertions) { #text } else { "" })
}

/// The notes of `fields`, named by `case` unless they say otherwise. A type
/// with one part and no name for it (`struct Speed(f32)`) is saved as that
/// part; the parts of a longer tuple can't be told apart by a name.
fn field_notes(fields: &Fields, case: Case, reflect: &TokenStream2) -> syn::Result<TokenStream2> {
    if let Fields::Unnamed(parts) = fields
        && let [part] = &parts.unnamed.iter().collect::<Vec<_>>()[..]
        && part.attrs.iter().any(|a| a.path().is_ident("field"))
    {
        let options = Options::of(&part.attrs)?;
        let help = help(&part.attrs);
        return Ok(quote!(#reflect::FieldNote { help: #help, #options ..#reflect::FieldNote::NONE },));
    }
    let Fields::Named(fields) = fields else {
        refuse_fields(
            fields,
            "`#[field(..)]` needs a field with a name, or a type with this one field",
        )?;
        return Ok(TokenStream2::new());
    };
    let mut out = TokenStream2::new();
    for field in &fields.named {
        let serde = Serde::of(&field.attrs);
        let Some(ident) = &field.ident else { continue };
        let options = Options::of(&field.attrs)?;
        if serde.skip {
            continue;
        }
        let name = serde.name(&case.of_field(&ident.unraw().to_string()));
        let help = help(&field.attrs);
        let optional = serde.default;
        let (not_saved, flatten) = (serde.not_saved, serde.flatten);
        out.extend(quote! {
            #reflect::FieldNote {
                name: #name,
                help: #help,
                optional: #optional,
                not_saved: #not_saved,
                flatten: #flatten,
                #options
                ..#reflect::FieldNote::NONE
            },
        });
    }
    Ok(out)
}

fn refuse_fields(fields: &Fields, why: &str) -> syn::Result<()> {
    let attrs = fields.iter().flat_map(|f| &f.attrs);
    match attrs.into_iter().find(|a| a.path().is_ident("field")) {
        Some(attr) => Err(syn::Error::new_spanned(attr, why)),
        None => Ok(()),
    }
}

/// The first paragraph of the doc comment, without the brackets of links.
fn help(attrs: &[Attribute]) -> TokenStream2 {
    let mut text = String::new();
    for attr in attrs.iter().filter(|a| a.path().is_ident("doc")) {
        let syn::Meta::NameValue(meta) = &attr.meta else {
            continue;
        };
        let Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(line),
            ..
        }) = &meta.value
        else {
            continue;
        };
        let line = line.value();
        // A block comment is one attribute of several lines.
        for line in line.split('\n').map(|l| l.trim().trim_start_matches("* ")) {
            // Code after a line of text ends the paragraph too.
            if line.is_empty() || line.starts_with("```") {
                if text.is_empty() {
                    continue;
                }
                return in_debug(&without_links(&text));
            }
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(line);
        }
    }
    in_debug(&without_links(&text))
}

/// `[Vec2](glam::Vec2)` and `[Vec2]` as `Vec2`.
fn without_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        rest = &rest[open + 1..];
        let Some(close) = rest.find(']') else {
            out.push('[');
            break;
        };
        let (inner, after) = (&rest[..close], &rest[close + 1..]);
        let target = after
            .strip_prefix('(')
            .and_then(|a| a.find(')').map(|end| &a[end + 1..]));
        // `[x, y]` is a list, not a link.
        let link = target.is_some() || (inner.starts_with('`') && inner.ends_with('`'));
        if link {
            out.push_str(inner);
        } else {
            out.push('[');
            out.push_str(inner);
            out.push(']');
        }
        rest = target.unwrap_or(after);
    }
    out.push_str(rest);
    out.replace('`', "").replace("**", "")
}

/// What `#[field(..)]` says.
#[derive(Default)]
struct Options {
    range: Option<TokenStream2>,
    limit: Option<TokenStream2>,
    unit: Option<LitStr>,
    asset: Option<LitStr>,
    handle: Option<LitStr>,
    angle: bool,
    layers: bool,
    read_only: bool,
}

impl quote::ToTokens for Options {
    fn to_tokens(&self, out: &mut TokenStream2) {
        for (name, value) in [("range", &self.range), ("limit", &self.limit)] {
            let name = syn::Ident::new(name, proc_macro2::Span::call_site());
            if let Some(value) = value {
                out.extend(quote!(#name: ::core::option::Option::Some(#value),));
            }
        }
        for (name, value) in [("unit", &self.unit), ("asset", &self.asset), ("handle", &self.handle)] {
            let name = syn::Ident::new(name, proc_macro2::Span::call_site());
            if let Some(value) = value {
                out.extend(quote!(#name: #value,));
            }
        }
        if self.angle {
            out.extend(quote!(angle: true,));
        }
        if self.layers {
            out.extend(quote!(layers: true,));
        }
        if self.read_only {
            out.extend(quote!(read_only: true,));
        }
    }
}

impl Options {
    fn of(attrs: &[Attribute]) -> syn::Result<Self> {
        let mut o = Self::default();
        for attr in attrs.iter().filter(|a| a.path().is_ident("field")) {
            if !matches!(attr.meta, syn::Meta::List(_)) {
                return Err(syn::Error::new_spanned(
                    attr,
                    "`#[field]` needs an option, as in `#[field(range = 0.0..=1.0)]`",
                ));
            }
            attr.parse_nested_meta(|meta| {
                let path = &meta.path;
                let is = |name: &str| path.is_ident(name);
                if is("range") {
                    o.range = Some(range(meta.value()?)?);
                } else if is("limit") {
                    o.limit = Some(range(meta.value()?)?);
                } else if is("unit") {
                    o.unit = Some(meta.value()?.parse()?);
                } else if is("asset") {
                    o.asset = Some(one_of(meta.value()?.parse()?, "kind of asset", &ASSETS)?);
                } else if is("handle") {
                    o.handle = Some(one_of(meta.value()?.parse()?, "handle", &HANDLES)?);
                } else if is("angle") {
                    o.angle = true;
                } else if is("layers") {
                    o.layers = true;
                } else if is("read_only") {
                    o.read_only = true;
                } else {
                    let option = quote!(#path).to_string().replace(' ', "");
                    let hint = if ["min", "max", "step"].contains(&option.as_str()) {
                        ": write both ends as a range, `range = 0.0..=1.0`"
                    } else if ["help", "doc", "description", "tooltip"].contains(&option.as_str()) {
                        ": the field's doc comment is its help"
                    } else {
                        ""
                    };
                    return Err(syn::Error::new_spanned(
                        path,
                        format!(
                            "unknown field option `{option}`{hint}. `#[field(..)]` takes `range = 0.0..=1.0`, \
                             `limit = 0.0..=1.0`, `unit = \"m/s\"`, `angle`, `asset = \"image\"`, \
                             `handle = \"radius\"`, `layers` and `read_only`"
                        ),
                    ));
                }
                Ok(())
            })?;
            if let (Some(_), Some(_)) = (&o.range, &o.limit) {
                return Err(syn::Error::new_spanned(
                    attr,
                    "`limit` is a range too: keep `range` for what a slider goes over, or `limit` to also refuse \
                     values outside",
                ));
            }
        }
        Ok(o)
    }
}

fn one_of(value: LitStr, what: &str, known: &[&str]) -> syn::Result<LitStr> {
    if known.contains(&value.value().as_str()) {
        return Ok(value);
    }
    let known: Vec<_> = known.iter().map(|k| format!("\"{k}\"")).collect();
    let message = format!("unknown {what} \"{}\": use one of {}", value.value(), known.join(", "));
    Err(syn::Error::new_spanned(value, message))
}

/// `0.0..=10.0`, with an end left out for none, as a pair of `f64`.
fn range(input: ParseStream) -> syn::Result<TokenStream2> {
    let start = input.span();
    let from = until_dots(input)?;
    let closed = if input.peek(syn::Token![..=]) {
        input.parse::<syn::Token![..=]>()?;
        true
    } else if input.peek(syn::Token![..]) {
        input.parse::<syn::Token![..]>()?;
        false
    } else {
        return Err(syn::Error::new(start, "expected a range, as in `0.0..=10.0`"));
    };
    let to = until_dots(input)?;
    if !closed && !to.is_empty() {
        return Err(syn::Error::new_spanned(
            to,
            "both ends belong to the range: write it with `..=`, as in `0.0..=10.0`",
        ));
    }
    if from.is_empty() && to.is_empty() {
        return Err(syn::Error::new(start, "a range needs at least one end, as in `0.0..`"));
    }
    let end = |end: TokenStream2, none: TokenStream2| if end.is_empty() { none } else { quote!((#end) as f64) };
    let from = end(from, quote!(::core::primitive::f64::NEG_INFINITY));
    let to = end(to, quote!(::core::primitive::f64::INFINITY));
    Ok(quote!((#from, #to)))
}

/// The tokens up to the dots of a range or the next comma.
fn until_dots(input: ParseStream) -> syn::Result<TokenStream2> {
    let mut tokens = TokenStream2::new();
    while !input.is_empty()
        && !input.peek(syn::Token![,])
        && !input.peek(syn::Token![..])
        && !input.peek(syn::Token![..=])
    {
        tokens.extend([input.parse::<proc_macro2::TokenTree>()?]);
    }
    Ok(tokens)
}

/// What serde's attributes say about names and what is saved.
#[derive(Default)]
struct Serde {
    rename: Option<String>,
    /// `rename_all`: of a struct's fields or an enum's variants.
    fields_as: Option<Case>,
    /// `rename_all_fields`: of the fields of an enum's variants.
    variant_fields_as: Option<Case>,
    default: bool,
    skip: bool,
    not_saved: bool,
    flatten: bool,
}

impl Serde {
    fn of(attrs: &[Attribute]) -> Self {
        let mut out = Self::default();
        for attr in attrs.iter().filter(|a| a.path().is_ident("serde")) {
            // serde reports its own mistakes.
            let _ = attr.parse_nested_meta(|meta| {
                let path = &meta.path;
                if path.is_ident("rename") {
                    out.rename = both_ways(&meta)?.or(out.rename.take());
                } else if path.is_ident("rename_all") {
                    out.fields_as = both_ways(&meta)?.and_then(|c| Case::of(&c)).or(out.fields_as);
                } else if path.is_ident("rename_all_fields") {
                    out.variant_fields_as = both_ways(&meta)?.and_then(|c| Case::of(&c)).or(out.variant_fields_as);
                } else {
                    out.default |= path.is_ident("default");
                    out.skip |= path.is_ident("skip") || path.is_ident("skip_deserializing");
                    out.not_saved |= path.is_ident("skip_serializing");
                    out.flatten |= path.is_ident("flatten");
                    // The value of any other option.
                    if meta.input.peek(syn::Token![=]) {
                        meta.value()?.parse::<Expr>()?;
                    } else if meta.input.peek(syn::token::Paren) {
                        let inside;
                        syn::parenthesized!(inside in meta.input);
                        inside.parse::<TokenStream2>()?;
                    }
                }
                Ok(())
            });
        }
        out
    }

    fn name(&self, name: &str) -> String {
        self.rename.clone().unwrap_or_else(|| name.to_string())
    }
}

/// The value of `rename = ".."`, or `rename(deserialize = "..")`: what is
/// read is what counts.
fn both_ways(meta: &syn::meta::ParseNestedMeta) -> syn::Result<Option<String>> {
    if meta.input.peek(syn::Token![=]) {
        return Ok(Some(meta.value()?.parse::<LitStr>()?.value()));
    }
    let mut read = None;
    meta.parse_nested_meta(|meta| {
        let value = meta.value()?.parse::<LitStr>()?.value();
        if meta.path.is_ident("deserialize") {
            read = Some(value);
        }
        Ok(())
    })?;
    Ok(read)
}

/// serde's ways to spell names (`rename_all`).
#[derive(Clone, Copy)]
enum Case {
    Same,
    Lower,
    Upper,
    Pascal,
    Camel,
    Snake,
    ScreamingSnake,
    Kebab,
    ScreamingKebab,
}

impl Case {
    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "lowercase" => Self::Lower,
            "UPPERCASE" => Self::Upper,
            "PascalCase" => Self::Pascal,
            "camelCase" => Self::Camel,
            "snake_case" => Self::Snake,
            "SCREAMING_SNAKE_CASE" => Self::ScreamingSnake,
            "kebab-case" => Self::Kebab,
            "SCREAMING-KEBAB-CASE" => Self::ScreamingKebab,
            _ => return None,
        })
    }

    /// Of a `snake_case` field.
    fn of_field(self, name: &str) -> String {
        let pascal = || {
            let mut out = String::new();
            let mut up = true;
            for c in name.chars() {
                if c == '_' {
                    up = true;
                } else if up {
                    out.push(c.to_ascii_uppercase());
                    up = false;
                } else {
                    out.push(c);
                }
            }
            out
        };
        match self {
            Self::Same | Self::Lower | Self::Snake => name.to_string(),
            Self::Upper | Self::ScreamingSnake => name.to_ascii_uppercase(),
            Self::Pascal => pascal(),
            Self::Camel => first_low(&pascal()),
            Self::Kebab => name.replace('_', "-"),
            Self::ScreamingKebab => name.to_ascii_uppercase().replace('_', "-"),
        }
    }

    /// Of a `PascalCase` variant.
    fn of_variant(self, name: &str) -> String {
        let snake = || {
            let mut out = String::new();
            for (i, c) in name.char_indices() {
                if i > 0 && c.is_uppercase() {
                    out.push('_');
                }
                out.push(c.to_ascii_lowercase());
            }
            out
        };
        match self {
            Self::Same | Self::Pascal => name.to_string(),
            Self::Lower => name.to_ascii_lowercase(),
            Self::Upper => name.to_ascii_uppercase(),
            Self::Camel => first_low(name),
            Self::Snake => snake(),
            Self::ScreamingSnake => snake().to_ascii_uppercase(),
            Self::Kebab => snake().replace('_', "-"),
            Self::ScreamingKebab => snake().to_ascii_uppercase().replace('_', "-"),
        }
    }
}

fn first_low(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_ascii_lowercase().to_string() + chars.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(attr: &Attribute) -> String {
        match Options::of(std::slice::from_ref(attr)) {
            Ok(_) => String::new(),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn a_misspelled_option_is_named() {
        let unknown = error(&syn::parse_quote!(#[field(rnge = 0.0..=1.0)]));
        assert!(
            unknown.contains("unknown field option `rnge`") && unknown.contains("`range ="),
            "{unknown}"
        );
        let asset = error(&syn::parse_quote!(#[field(asset = "sond")]));
        assert!(asset.contains("\"sond\"") && asset.contains("\"sound\""), "{asset}");
        let handle = error(&syn::parse_quote!(#[field(handle = "radios")]));
        assert!(
            handle.contains("\"radios\"") && handle.contains("\"radius\""),
            "{handle}"
        );
        let min = error(&syn::parse_quote!(#[field(min = 0.0)]));
        assert!(min.contains("`range = 0.0..=1.0`"), "{min}");
        assert_eq!(
            error(&syn::parse_quote!(#[field(limit = 0.0..=1.0, unit = "s", angle)])),
            ""
        );
    }
}
