//! Xcode's App Intents build steps, on Linux: what appintentsmetadataprocessor (Metadata.appintents/
//! extract.actionsdata, version.json) and appintentsnltrainingprocessor (root.ssu.yaml, nlu/<md5>.version,
//! nlu/nlu.lzfse) write and what appshortcutstringsprocessor reports of an AppShortcuts.xcstrings, from the same
//! inputs: the .swiftconstvalues swiftc writes (-emit-const-values -const-gather-protocols-list), the module name,
//! bundle id, Info.plist, and Xcode's SiriSSUKitModel resources.
//! Byte for byte Xcode 27's output; a construct not reproduced exactly is an error naming it, never guessed metadata.
//! Platform-neutral (ship-mac uses it; App Shortcuts are trained for iOS only, as Xcode does).
use crate::macho::{be32, be64, le32, Fat, LoadCommands, MH_MAGIC, MH_MAGIC_64};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

#[derive(clap::Args, Debug, Default)]
pub struct Opts {
    #[arg(long, short = 'm')]
    pub module_name: String,
    #[arg(long)]
    pub bundle_identifier: String,
    /// the .app or .appex directory
    #[arg(long, short = 'o')]
    pub output: PathBuf,
    /// Xcode's file lists of .swiftconstvalues
    #[arg(long = "swift-const-vals-list", alias = "scl")]
    pub lists: Vec<PathBuf>,
    #[arg(long = "const-values", num_args = 0..)]
    pub const_values: Vec<PathBuf>,
    /// the linked executable: nothing is extracted unless it loads AppIntents
    #[arg(long)]
    pub binary_file: Option<PathBuf>,
    /// extract without looking at the binary (a package's object file)
    #[arg(long)]
    pub force: bool,
    /// the iPhoneOS SDK (UTType identifiers)
    #[arg(long)]
    pub sdk_root: Option<PathBuf>,
    #[arg(long, default_value = "27A266a")]
    pub xcode_version: String,
    /// Info.plist for App Shortcuts training (default: OUTPUT/Info.plist)
    #[arg(long)]
    pub info_plist: Option<PathBuf>,
    /// Xcode's SiriSSUKitModel.framework Resources directory
    #[arg(long)]
    pub ssu_resources: Option<PathBuf>,
    /// the NLU archive's timestamp (default: SOURCE_DATE_EPOCH, else now)
    #[arg(long)]
    pub timestamp: Option<i64>,
    #[arg(long, default_value = "iOS")]
    pub platform_family: String,
}

// --- const values ----------------------------------------------------------------------------------------------------

/// 'A.B<C, D<E>>' -> ('A.B', ['C', 'D<E>'])
fn split_generic(name: &str) -> (&str, Vec<String>) {
    let Some(lt) = name.find('<').filter(|_| name.ends_with('>')) else { return (name, vec![]) };
    let (mut args, mut depth, mut cur) = (vec![], 0, String::new());
    for ch in name[lt + 1..name.len() - 1].chars() {
        match ch {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ => {}
        }
        if ch == ',' && depth == 0 {
            args.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    args.push(cur.trim().to_string());
    (&name[..lt], args)
}

fn short(t: &str) -> &str {
    t.rsplit('.').next().unwrap_or(t)
}

fn st<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

/// An InitCall's arguments, in order
fn args_of(v: &Value) -> Vec<(&str, &Value)> {
    v["arguments"].as_array().into_iter().flatten().map(|a| (st(a, "label"), a)).collect()
}

fn arg<'a>(a: &[(&str, &'a Value)], l: &str) -> Option<&'a Value> {
    a.iter().rev().find(|(k, _)| *k == l).map(|x| x.1)
}

fn is_nil(a: Option<&Value>) -> bool {
    a.is_none_or(|a| matches!(st(a, "valueKind"), "NilLiteral" | "Runtime"))
}

fn literal<'a>(a: &'a Value, what: &str) -> Result<&'a str> {
    ensure!(st(a, "valueKind") == "RawLiteral", "{what}: expected a literal, got {}", st(a, "valueKind"));
    a["value"].as_str().with_context(|| format!("{what}: a literal that is not a string"))
}

/// A RawLiteral or InterpolatedStringLiteral as App Intents' key form: 'text ${name} text'
fn template(n: &Value, what: &str) -> Result<String> {
    match st(n, "valueKind") {
        "RawLiteral" => Ok(st(n, "value").into()),
        "InterpolatedStringLiteral" => {
            let mut out = String::new();
            for seg in n["value"]["segments"].as_array().into_iter().flatten() {
                match st(seg, "valueKind") {
                    "RawLiteral" => out += st(seg, "value"),
                    "Enum" => out += &format!("${{{}}}", st(&seg["value"], "name")),
                    "KeyPath" => out += &format!("${{{}}}", st(&seg["value"], "path").trim_start_matches('$')),
                    k => bail!("{what}: unsupported interpolation segment {k}"),
                }
            }
            Ok(out)
        }
        k => bail!("{what}: expected a string literal, got {k}"),
    }
}

fn localized(key: String) -> Value {
    json!({"alternatives": [], "key": key})
}

fn localized_node(n: &Value, what: &str) -> Result<Value> {
    match st(n, "valueKind") {
        "RawLiteral" | "InterpolatedStringLiteral" => Ok(localized(template(n, what)?)),
        "InitCall" if st(&n["value"], "type") == "Foundation.LocalizedStringResource" => {
            let a = args_of(&n["value"]);
            let extra: Vec<&str> = a.iter().filter(|(k, v)| !k.is_empty() && !is_nil(Some(v))).map(|x| x.0).collect();
            ensure!(extra.is_empty(), "{what}: LocalizedStringResource arguments {extra:?} are not supported");
            Ok(localized(template(arg(&a, "").context("no string")?, what)?))
        }
        k => bail!("{what}: unsupported localized string form {k}"),
    }
}

fn availability(e: &Value) -> Result<Value> {
    let mut out = json!({"LNPlatformNameWildcard": {"introducedVersion": "*"}});
    for a in e["availabilityAttributes"].as_array().into_iter().flatten() {
        let known = a.as_object().is_some_and(|o| o.keys().all(|k| ["platform", "introducedVersion", "isUnavailable", "isDeprecated"].contains(&k.as_str())));
        let flag = |k: &str| a.get(k).is_some_and(|v| v.as_bool().unwrap_or(!v.is_null()));
        ensure!(known && !flag("isUnavailable") && !flag("isDeprecated"), "{}: unsupported availability attribute {a}", st(e, "typeName"));
        ensure!(st(a, "platform") == "iOS", "{}: unsupported availability platform {}", st(e, "typeName"), st(a, "platform"));
        out["LNPlatformNameIOS"] = json!({"introducedVersion": a["introducedVersion"]});
    }
    Ok(out)
}

fn visible() -> Value {
    json!({"assistantOnly": false, "isDiscoverable": true})
}

struct Module {
    entries: Vec<Value>,
}

impl Module {
    fn conforms(e: &Value, proto: &str) -> bool {
        e["conformances"].as_array().is_some_and(|c| c.iter().any(|x| x == proto))
    }
    fn of(&self, proto: &str) -> Vec<&Value> {
        self.entries.iter().filter(|e| Self::conforms(e, proto)).collect()
    }
    fn entry(&self, t: &str) -> Option<&Value> {
        self.entries.iter().find(|e| st(e, "typeName") == t)
    }
    fn is(&self, t: &str, proto: &str) -> bool {
        self.entry(t).is_some_and(|e| Self::conforms(e, proto))
    }
}

fn prop<'a>(e: &'a Value, label: &str) -> Option<&'a Value> {
    e["properties"].as_array()?.iter().find(|p| st(p, "label") == label)
}

fn alias<'a>(e: &'a Value, name: &str) -> Option<&'a Value> {
    e["associatedTypeAliases"].as_array()?.iter().find(|a| st(a, "typeAliasName") == name)
}

// --- value types -----------------------------------------------------------------------------------------------------

fn prim(n: i64) -> Value {
    json!({"primitive": {"wrapper": {"typeIdentifier": n}}})
}

fn array_of(v: Value) -> Value {
    json!({"array": {"wrapper": {"capabilities": 3, "memberValueType": v}}})
}

fn resolvable(v: Value) -> Value {
    json!({"kindValue": 0, "valueType": v})
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Primitive(i64),
    Intents(i64),
    Measurement(i64),
    Entity,
    Enum,
    Array,
}

struct ValueType {
    type_name: String,
    kind: Kind,
    element: Option<Box<ValueType>>,
    json: Value,
}

impl ValueType {
    fn new(m: &Module, t: &str, what: &str) -> Result<ValueType> {
        let (base, args) = split_generic(t);
        let prims = [
            ("Swift.String", 0),
            ("Swift.Bool", 1),
            ("Swift.Int", 2),
            ("Swift.Double", 7),
            ("Foundation.Date", 8),
            ("Foundation.DateComponents", 9),
            ("Foundation.URL", 11),
            ("Foundation.AttributedString", 12),
        ];
        let intents = [("AppIntents.IntentPerson", 3), ("AppIntents.IntentFile", 12), ("AppIntents.IntentCurrencyAmount", 14)];
        let (kind, element, json) = if base == "Swift.Array" {
            let el = ValueType::new(m, &args[0], what)?;
            ensure!(el.kind != Kind::Array, "{what}: nested arrays are not supported");
            let j = array_of(el.json.clone());
            (Kind::Array, Some(Box::new(el)), j)
        } else if let Some(&(_, id)) = prims.iter().find(|p| p.0 == t) {
            (Kind::Primitive(id), None, prim(id))
        } else if let Some(&(_, id)) = intents.iter().find(|p| p.0 == t) {
            (Kind::Intents(id), None, json!({"intents": {"wrapper": {"typeIdentifier": id}}}))
        } else if base == "Foundation.Measurement" && args.first().is_some_and(|a| a == "Foundation.UnitLength") {
            (Kind::Measurement(1), None, json!({"measurement": {"wrapper": {"unitType": 1}}}))
        } else if m.is(t, "AppIntents.AppEntity") {
            (Kind::Entity, None, json!({"entity": {"wrapper": {"typeName": short(t)}}}))
        } else if m.is(t, "AppIntents.AppEnum") {
            (Kind::Enum, None, json!({"linkEnumeration": {"wrapper": {"identifier": short(t)}}}))
        } else {
            bail!("{what}: unsupported value type {t}")
        };
        Ok(ValueType { type_name: t.into(), kind, element, json })
    }

    /// Xcode emits these in hash-table order, which differs from run to run; this order is fixed
    fn resolvable_inputs(&self) -> Vec<Value> {
        let p = |ids: &[i64]| ids.iter().map(|&i| resolvable(prim(i))).collect::<Vec<_>>();
        match self.kind {
            Kind::Primitive(0) => {
                let mut v = p(&[0, 2]);
                v.push(resolvable(array_of(prim(2))));
                v
            }
            Kind::Primitive(1) => p(&[1]),
            Kind::Primitive(2) => p(&[2, 7, 0]),
            Kind::Primitive(7) => p(&[7, 2, 0]),
            Kind::Primitive(8) => p(&[8]),
            Kind::Primitive(9) => p(&[9]),
            Kind::Primitive(11) => p(&[0, 11]),
            Kind::Primitive(12) => p(&[12, 0]),
            Kind::Intents(12) | Kind::Measurement(_) => vec![resolvable(self.json.clone())],
            _ => vec![],
        }
    }

    fn file_type(&self) -> bool {
        self.kind == Kind::Intents(12) || self.element.as_ref().is_some_and(|e| e.kind == Kind::Intents(12))
    }
}

fn unwrap_optional(t: &str) -> (String, bool) {
    let (base, args) = split_generic(t);
    if base == "Swift.Optional" {
        (args[0].clone(), true)
    } else {
        (t.into(), false)
    }
}

/// UTType members -> identifiers, from the SDK's UTCoreTypes.h ("UTI: public.jpeg")
fn uttypes(sdk: Option<&Path>) -> Vec<(String, String)> {
    let p = sdk.unwrap_or(Path::new("")).join("System/Library/Frameworks/UniformTypeIdentifiers.framework/Headers/UTCoreTypes.h");
    let Ok(text) = std::fs::read_to_string(p) else { return vec![] };
    // the non-greedy span between an "UTI:" and the next declaration
    let decl = regex_lite::Regex::new(r"UT_EXPORT UTType \*const UTType(\w+)").unwrap();
    let uti = regex_lite::Regex::new(r"UTI:\s*(\S+)").unwrap();
    let mut out = vec![];
    let mut pos = 0;
    while let Some(u) = uti.captures_at(&text, pos) {
        let m = u.get(0).unwrap();
        let Some(d) = decl.captures_at(&text, m.end()) else { break };
        // another UT_EXPORT in between: this UTI line documents nothing declared next
        if !text[m.end()..d.get(0).unwrap().start()].contains("UT_EXPORT") {
            out.push((d[1].to_lowercase(), u[1].to_string()));
        }
        pos = m.end();
    }
    out
}

// --- parameters ------------------------------------------------------------------------------------------------------

fn tsm(key: &str, kind: &str, v: Value) -> [Value; 2] {
    [key.into(), json!({kind: {"wrapper": v}})]
}

fn enum_case(m: &Module, vt: &ValueType, case: &str) -> Result<Value> {
    let e = m.entry(&vt.type_name).context("enum")?;
    let c = e["cases"].as_array().into_iter().flatten().find(|c| st(c, "name") == case).with_context(|| format!("{}: unknown case {case}", vt.type_name))?;
    Ok(c.get("rawValue").cloned().unwrap_or_else(|| c["name"].clone()))
}

fn json_number(s: &str) -> Result<Value> {
    let v: f64 = s.trim().parse().with_context(|| format!("not a number: {s}"))?;
    Ok(if v.fract() == 0.0 && v.abs() < 1e15 { json!(v as i64) } else { json!(v) })
}

fn flag(a: &Value, what: &str) -> Result<i64> {
    Ok((literal(a, what)? == "true") as i64)
}

fn parameter(m: &Module, owner: &Value, p: &Value, uts: &[(String, String)]) -> Result<Value> {
    let name = st(p, "label").trim_start_matches('_');
    let what = format!("{}.{name}", st(owner, "typeName"));
    let (wrapper, wargs) = split_generic(st(p, "type"));
    ensure!(wrapper == "AppIntents.IntentParameter", "{what}: unsupported property wrapper {wrapper}");
    let (vtype, optional) = unwrap_optional(&wargs[0]);
    let vt = ValueType::new(m, &vtype, &what)?;
    ensure!(st(p, "valueKind") == "InitCall", "{what}: @Parameter arguments must be compile-time constants");
    let a = args_of(&p["value"]);
    let mut out = json!({
        "capabilities": 0, "dynamicOptionsSupport": 0, "inputConnectionBehavior": 0, "isInput": false, "isOptional": optional,
        "name": name, "resolvableInputTypes": vt.resolvable_inputs(), "title": localized_node(arg(&a, "title").context("no title")?, &what)?,
        "typeSpecificMetadata": [], "valueType": vt.json,
    });
    let (mut t, mut caps, mut options_provider) = (vec![], 0i64, false);
    for (label, x) in &a {
        if ["title", "requestValueDialog", "requestDisambiguationDialog", "supportedValues"].contains(label) || is_nil(Some(x)) {
            continue;
        }
        let ename = || st(&x["value"], "name");
        match *label {
            "description" => out["parameterDescription"] = localized_node(x, &what)?,
            "default" => {
                caps |= 1;
                let k = "LNValueTypeSpecificMetadataKeyDefaultValue";
                let pair = match (vt.kind, st(x, "valueKind")) {
                    (Kind::Enum, "Enum") => tsm(k, "string", enum_case(m, &vt, ename())?),
                    (Kind::Primitive(0), "RawLiteral") => tsm(k, "string", x["value"].clone()),
                    (Kind::Primitive(2), "RawLiteral") => tsm(k, "int", json!(st(x, "value").parse::<i64>()?)),
                    (Kind::Primitive(1), "RawLiteral") => tsm(k, "int", json!((st(x, "value") == "true") as i64)),
                    (_, kind) => bail!("{what}: unsupported default value {kind} for {}", vt.type_name),
                };
                t.extend(pair);
            }
            "inclusiveRange" => {
                ensure!(st(x, "valueKind") == "Tuple", "{what}: inclusiveRange must be a literal tuple");
                let (lo, hi) = (&x["value"][0], &x["value"][1]);
                t.extend(tsm("LNValueTypeMetadataKeyNumberUpperBound", "double", json_number(literal(hi, &what)?)?));
                t.extend(tsm("LNValueTypeMetadataKeyNumberLowerBound", "double", json_number(literal(lo, &what)?)?));
                t.extend(tsm("LNValueTypeMetadataKeyNumberRangeType", "int", json!(0)));
            }
            "controlStyle" => {
                let v = match ename() {
                    "field" => 1,
                    "slider" => 2,
                    s => bail!("{what}: unsupported controlStyle {s}"),
                };
                t.extend(tsm("LNValueTypeMetadataKeyNumberControlStyle", "int", json!(v)));
            }
            "inputOptions" => {
                ensure!(st(x, "valueKind") == "InitCall", "{what}: inputOptions must be a literal initializer");
                for (l, o) in args_of(&x["value"]) {
                    if is_nil(Some(o)) {
                        continue;
                    }
                    let name = st(&o["value"], "name");
                    let (k, v) = match l {
                        "keyboardType" => {
                            ("LNValueTypeMetadataKeyStringKeyboardType", [("default", 0), ("URL", 2)].iter().find(|c| c.0 == name).with_context(|| format!("{what}: keyboardType {name}"))?.1)
                        }
                        "capitalizationType" => {
                            ("LNValueTypeMetadataKeyStringCapitalizationType", [("none", 0)].iter().find(|c| c.0 == name).with_context(|| format!("{what}: capitalizationType {name}"))?.1)
                        }
                        "multiline" => ("LNValueTypeMetadataKeyStringMultiline", flag(o, &what)?),
                        "autocorrect" => ("LNValueTypeMetadataKeyStringAutocorrect", flag(o, &what)?),
                        _ => bail!("{what}: unsupported inputOptions argument {l}"),
                    };
                    t.extend(tsm(k, "int", json!(v)));
                }
            }
            "inputConnectionBehavior" => {
                let b = match (st(x, "valueKind"), ename()) {
                    ("Enum", "default") => 0,
                    ("Enum", "connectToPreviousIntentResult") => 2,
                    _ => bail!("{what}: unsupported inputConnectionBehavior"),
                };
                out["inputConnectionBehavior"] = json!(b);
                out["isInput"] = json!(b == 2);
            }
            "supportedContentTypes" if vt.file_type() => {
                ensure!(st(x, "valueKind") == "Array", "{what}: supportedContentTypes must be an array literal");
                let mut els = vec![];
                for el in x["value"].as_array().into_iter().flatten() {
                    let member = if st(el, "valueKind") == "MemberReference" { st(&el["value"], "memberLabel") } else { "" };
                    let uti = uts
                        .iter()
                        .find(|u| u.0 == member.to_lowercase())
                        .with_context(|| format!("{what}: unknown UTType member {} (pass --sdk-root)", if member.is_empty() { "None" } else { member }))?;
                    els.push(json!({"string": {"wrapper": uti.1}}));
                }
                t.extend(["LNValueTypeMetadataKeyFileSupportedTypes".into(), json!({"array": {"elements": els}})]);
            }
            "optionsProvider" => {
                let ok = st(x, "valueKind") == "InitCall" && m.is(st(&x["value"], "type"), "AppIntents.DynamicOptionsProvider");
                ensure!(ok, "{what}: optionsProvider must initialize a DynamicOptionsProvider of this module");
                caps |= 8;
                options_provider = true;
            }
            _ => bail!("{what}: unsupported @Parameter argument {label}"),
        }
    }
    if let Kind::Measurement(id) = vt.kind {
        let mut m2: Vec<Value> = tsm("LNValueTypeMetadataKeyMeasurementUnitType", "int", json!(id)).into();
        m2.extend(tsm("LNValueTypeMetadataKeyMeasurementUnitAdjustsForLocale", "int", json!(0)));
        m2.extend(t);
        t = m2;
    }
    let target = vt.element.as_deref().unwrap_or(&vt);
    let string_query = target.kind == Kind::Entity && m.is(&query_type(m.entry(&target.type_name).unwrap())?, "AppIntents.EntityStringQuery");
    if options_provider {
        ensure!(!string_query, "{what}: optionsProvider on an entity with an EntityStringQuery is not supported");
        out["dynamicOptionsSupport"] = json!(1);
    } else if target.kind == Kind::Entity {
        out["dynamicOptionsSupport"] = json!(if string_query { 2 } else { 1 });
    }
    out["capabilities"] = json!(caps);
    out["typeSpecificMetadata"] = Value::Array(t);
    Ok(out)
}

// --- actions ---------------------------------------------------------------------------------------------------------

const WIDGET: &str = "com.apple.link.systemProtocol.WidgetConfiguration";

/// The AppIntents protocols an intent conforms to that Xcode 27.2 records as system protocols
/// (`com.apple.link.systemProtocol.<name>`); SystemIntent and DeprecatedAppIntent have none
const SYSTEM_PROTOCOLS: [(&str, &str); 8] = [
    ("AppIntents.AudioPlaybackIntent", "AudioStarting"),
    ("AppIntents.AudioRecordingIntent", "AudioRecording"),
    ("AppIntents.LiveActivityIntent", "SessionStarting"),
    ("AppIntents.ForegroundContinuableIntent", "ForegroundContinuable"),
    ("AppIntents.ProgressReportingIntent", "ProgressReporting"),
    ("AppIntents.CameraCaptureIntent", "CameraCapture"),
    ("AppIntents.PushToTalkTransmissionIntent", "PushToTalkTransmission"),
    ("AppIntents.UndoableIntent", "Undoable"),
];

/// An intent's system protocols, in the order of its conformances (Xcode's order changes from run to run)
fn system_protocols(e: &Value, widget: bool) -> Vec<String> {
    let mut v: Vec<String> = widget.then(|| WIDGET.to_string()).into_iter().collect();
    for c in e["conformances"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if let Some((_, n)) = SYSTEM_PROTOCOLS.iter().find(|(p, _)| *p == c) {
            v.push(format!("com.apple.link.systemProtocol.{n}"));
        }
    }
    v
}

fn output_metadata(m: &Module, e: &Value) -> Result<(i64, Option<Value>)> {
    let r = alias(e, "PerformResult").with_context(|| format!("{}: no PerformResult in const values", st(e, "typeName")))?;
    if st(r, "substitutedTypeName") == "Swift.Never" {
        return Ok((8, None));
    }
    let mut flags = 0;
    for p in r["opaqueTypeProtocolRequirements"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        flags |= match p {
            "AppIntents.OpensIntent" => 1,
            "AppIntents.ShowsSnippetView" => 2,
            "AppIntents.ProvidesDialog" => 4,
            "AppIntents.IntentResult" | "AppIntents.ReturnsValue" => 0,
            _ => bail!("{}: unsupported perform() result protocol {p}", st(e, "typeName")),
        };
    }
    let mut out = None;
    for req in r["opaqueTypeSameTypeRequirements"].as_array().into_iter().flatten() {
        ensure!(st(req, "typeAliasName") == "AppIntents.IntentResult.Value", "{}: unsupported result requirement {}", st(e, "typeName"), st(req, "typeAliasName"));
        out = Some(ValueType::new(m, st(req, "substitutedTypeName"), &format!("{}.perform", st(e, "typeName")))?.json);
    }
    Ok((flags, out))
}

fn static_value<'a>(e: &'a Value, label: &str) -> Result<Option<&'a Value>> {
    let Some(p) = prop(e, label) else { return Ok(None) };
    ensure!(st(p, "isStatic") == "true", "{}.{label} must be static", st(e, "typeName"));
    Ok(Some(p))
}

fn bool_value(e: &Value, label: &str, dflt: bool) -> Result<(bool, bool)> {
    Ok(match static_value(e, label)? {
        None => (dflt, false),
        Some(p) => (literal(p, &format!("{}.{label}", st(e, "typeName")))? == "true", true),
    })
}

fn description(e: &Value) -> Result<Option<Value>> {
    let Some(p) = static_value(e, "description")? else { return Ok(None) };
    let what = format!("{}.description", st(e, "typeName"));
    if matches!(st(p, "valueKind"), "RawLiteral" | "InterpolatedStringLiteral") {
        return Ok(Some(json!({"descriptionText": localized_node(p, &what)?, "searchKeywords": []})));
    }
    ensure!(st(p, "valueKind") == "InitCall" && st(&p["value"], "type") == "AppIntents.IntentDescription", "{what}: unsupported description form");
    let a = args_of(&p["value"]);
    let mut out = json!({"descriptionText": localized_node(arg(&a, "").context("no text")?, &what)?, "searchKeywords": []});
    for (l, x) in a {
        if l.is_empty() || is_nil(Some(x)) {
            continue;
        }
        match l {
            "categoryName" => out["categoryName"] = json!({"title": localized_node(x, &what)?}),
            "searchKeywords" => out["searchKeywords"] = Value::Array(x["value"].as_array().into_iter().flatten().map(|k| localized_node(k, &what)).collect::<Result<_>>()?),
            _ => bail!("{what}: unsupported IntentDescription argument {l}"),
        }
    }
    Ok(Some(out))
}

fn parameter_summary(e: &Value) -> Result<Option<Value>> {
    let Some(p) = static_value(e, "parameterSummary")? else { return Ok(None) };
    let what = format!("{}.parameterSummary", st(e, "typeName"));
    ensure!(st(p, "valueKind") == "InitCall" && st(&p["value"], "type").starts_with("AppIntents.IntentParameterSummary<"), "{what}: only Summary(\"...\") {{ ... }} is supported");
    let (mut text, mut others) = (None, vec![]);
    for a in p["value"]["arguments"].as_array().into_iter().flatten() {
        let (l, k) = (st(a, "label"), st(a, "valueKind"));
        if l == "table" && is_nil(Some(a)) {
            continue;
        }
        if l.is_empty() && matches!(k, "RawLiteral" | "InterpolatedStringLiteral") && text.is_none() {
            text = Some(a);
        } else if l.is_empty() && k == "Builder" {
            for member in a["value"]["members"].as_array().into_iter().flatten() {
                let el = &member["element"];
                ensure!(st(member, "kind") == "buildExpression" && st(el, "valueKind") == "KeyPath", "{what}: unsupported Summary member {}", st(el, "valueKind"));
                others.push(st(&el["value"], "path").trim_start_matches('$').to_string());
            }
        } else {
            bail!("{what}: unsupported Summary argument '{l}' ({k})");
        }
    }
    let text = text.with_context(|| format!("{what}: Summary has no string"))?;
    let ids: Vec<&str> = if st(text, "valueKind") == "InterpolatedStringLiteral" {
        text["value"]["segments"].as_array().into_iter().flatten().filter(|s| st(s, "valueKind") == "KeyPath").map(|s| st(&s["value"], "path").trim_start_matches('$')).collect()
    } else {
        vec![]
    };
    Ok(Some(json!({"actionSummary": {"wrapper": {"otherParameterIdentifiers": others, "summaryString": {"formatString": template(text, &what)?, "parameterIdentifiers": ids}}}})))
}

fn is_parameter(p: &Value, wrapper: &str) -> bool {
    st(p, "label").starts_with('_') && split_generic(st(p, "type")).0 == wrapper
}

fn action(m: &Module, e: &Value, uts: &[(String, String)]) -> Result<Value> {
    let name = st(e, "typeName");
    let widget = Module::conforms(e, "AppIntents.WidgetConfigurationIntent");
    let (discoverable, explicit) = bool_value(e, "isDiscoverable", !widget)?;
    let camera = Module::conforms(e, "AppIntents.CameraCaptureIntent");
    // (a camera capture intent opens its app unless it says otherwise; a foreground-continuable one has mode 8)
    let (open_app, _) = bool_value(e, "openAppWhenRun", camera)?;
    let modes = if open_app { 2 } else if Module::conforms(e, "AppIntents.ForegroundContinuableIntent") { 8 } else { 1 };
    let auth = static_value(e, "authenticationPolicy")?;
    let (flags, output) = output_metadata(m, e)?;
    let params: Vec<Value> = e["properties"].as_array().into_iter().flatten().filter(|p| is_parameter(p, "AppIntents.IntentParameter")).map(|p| parameter(m, e, p, uts)).collect::<Result<_>>()?;
    let title = static_value(e, "title")?.with_context(|| format!("{name}: missing static title"))?;
    let auth_v = match auth.map(|a| st(&a["value"], "name")) {
        None | Some("alwaysAllowed") => 0,
        Some("requiresAuthentication") => 1,
        Some("requiresLocalDeviceAuthentication") => 2,
        Some(p) => bail!("{name}: unsupported authenticationPolicy {p}"),
    };
    let protos = system_protocols(e, widget);
    let proto: Vec<Value> = protos.iter().flat_map(|p| [json!(p), json!({"empty": {}})]).collect();
    let mut out = json!({
        "assistantDefinedSchemaTraits": [], "assistantDefinedSchemas": [], "authenticationPolicy": auth_v, "availabilityAnnotations": availability(e)?,
        "effectiveBundleIdentifiers": [], "fullyQualifiedTypeName": name, "identifier": short(name), "isAuthPolExplicit": auth.is_some(),
        "isDiscoverable": discoverable, "mangledTypeName": e["mangledTypeName"], "mangledTypeNameByBundleIdentifier": {}, "mangledTypeNameByBundleIdentifierV2": {},
        "mangledTypeNameV2": e["mangledTypeName"], "openAppWhenRun": open_app, "outputFlags": flags, "parameters": params, "presentationStyle": 0,
        "requiredCapabilities": [], "supportedModes": modes, "systemProtocolMetadata": proto, "systemProtocolMetadataV2": proto,
        "systemProtocols": protos, "title": localized_node(title, &format!("{name}.title"))?,
        "typeSpecificMetadata": [], "visibilityMetadata": {"assistantOnly": false, "isDiscoverable": if explicit { discoverable } else { true }},
    });
    if let Some(o) = output {
        out["outputType"] = o;
    }
    if let Some(d) = description(e)? {
        out["descriptionMetadata"] = d;
    }
    if let Some(s) = parameter_summary(e)? {
        out["actionConfiguration"] = s;
    }
    Ok(out)
}

// --- entities, queries, enums ----------------------------------------------------------------------------------------

/// typeDisplayRepresentation (or the older typeDisplayName): (name, numericFormat)
fn display_type_name(e: &Value) -> Result<(Value, Option<Value>)> {
    let what = format!("{}.typeDisplayRepresentation", st(e, "typeName"));
    if let Some(p) = prop(e, "typeDisplayRepresentation").filter(|p| st(p, "valueKind") != "Runtime") {
        if st(p, "valueKind") == "InitCall" {
            let a = args_of(&p["value"]);
            let numeric = arg(&a, "numericFormat");
            let numeric = if is_nil(numeric) { None } else { Some(localized_node(numeric.unwrap(), &what)?) };
            return Ok((localized_node(arg(&a, "name").context("no name")?, &what)?, numeric));
        }
        return Ok((localized_node(p, &what)?, None));
    }
    if let Some(p) = prop(e, "typeDisplayName").filter(|p| st(p, "valueKind") != "Runtime") {
        return Ok((localized_node(p, &format!("{}.typeDisplayName", st(e, "typeName")))?, None));
    }
    bail!("{what} must be static, have a compile-time constant value, and cannot be computed or dynamic")
}

fn query_type(e: &Value) -> Result<String> {
    Ok(st(alias(e, "DefaultQuery").with_context(|| format!("{}: no DefaultQuery in const values", st(e, "typeName")))?, "substitutedTypeName").to_string())
}

fn entity(m: &Module, e: &Value) -> Result<Value> {
    let name = st(e, "typeName");
    let (shown, numeric) = display_type_name(e)?;
    let mut props = vec![];
    for p in e["properties"].as_array().into_iter().flatten().filter(|p| is_parameter(p, "AppIntents.EntityProperty")) {
        ensure!(st(p, "valueKind") == "InitCall", "{name}.{}: @Property arguments must be compile-time constants", st(p, "label"));
        let pname = st(p, "label").trim_start_matches('_');
        let what = format!("{name}.{pname}");
        let (vtype, optional) = unwrap_optional(&split_generic(st(p, "type")).1[0]);
        let vt = ValueType::new(m, &vtype, &what)?;
        let a = args_of(&p["value"]);
        let extra: Vec<&str> = a.iter().filter(|(k, v)| *k != "title" && !is_nil(Some(v))).map(|x| x.0).collect();
        ensure!(extra.is_empty(), "{what}: unsupported @Property arguments {extra:?}");
        props.push(json!({"capabilities": 0, "identifier": pname, "isOptional": optional, "title": localized_node(arg(&a, "title").context("no title")?, &what)?, "valueType": vt.json}));
    }
    let mut out = json!({
        "assistantDefinedSchemas": [], "availabilityAnnotations": availability(e)?, "defaultQueryIdentifier": query_type(e)?, "displayTypeName": shown,
        "effectiveBundleIdentifiers": [], "entitySyncMetadata": {"entitySyncType": 0}, "fullyQualifiedTypeName": name, "mangledTypeName": e["mangledTypeName"],
        "mangledTypeNameByBundleIdentifier": {}, "properties": props, "requiredCapabilities": [], "systemProtocolMetadata": [], "systemProtocolMetadataV2": [],
        "transient": false, "typeName": short(name), "typeSpecificMetadata": [], "visibilityMetadata": visible(),
    });
    if let Some(n) = numeric {
        out["numericFormatTypeName"] = n;
    }
    Ok(out)
}

fn query(e: &Value, default_for: &[String]) -> Result<Value> {
    let name = st(e, "typeName");
    for p in ["AppIntents.EntityPropertyQuery", "AppIntents.IndexedEntityQuery", "AppIntents.IntentValueQuery"] {
        ensure!(!Module::conforms(e, p), "{name}: {p} is not supported");
    }
    ensure!(!e["properties"].as_array().into_iter().flatten().any(|p| is_parameter(p, "AppIntents.IntentParameter")), "{name}: query parameters are not supported");
    let ent = short(st(alias(e, "Entity").with_context(|| format!("{name}: no Entity in const values"))?, "substitutedTypeName")).to_string();
    let caps = 66 | if Module::conforms(e, "AppIntents.EnumerableEntityQuery") { 1 } else { 0 } | if Module::conforms(e, "AppIntents.EntityStringQuery") { 4 } else { 0 };
    Ok(json!({
        "availabilityAnnotations": availability(e)?, "capabilities": caps, "defaultQueryForEntity": default_for.iter().any(|d| d == name),
        "effectiveBundleIdentifiers": [], "entityType": ent, "fullyQualifiedIdentifier": name, "identifier": short(name), "mangledTypeName": e["mangledTypeName"],
        "mangledTypeNameByBundleIdentifier": {}, "parameters": [], "queryType": short(name), "resultValueType": {"entity": {"wrapper": {"typeName": ent}}},
        "sortingOptions": [], "visibilityMetadata": visible(),
    }))
}

fn display_representation(n: &Value, what: &str) -> Result<Value> {
    let k = st(n, "valueKind");
    if matches!(k, "RawLiteral" | "InterpolatedStringLiteral") {
        return Ok(json!({"title": localized_node(n, what)?}));
    }
    ensure!(k == "InitCall" && st(&n["value"], "type") == "AppIntents.DisplayRepresentation", "{what}: unsupported DisplayRepresentation form {k}");
    let mut out = Map::new();
    for (l, a) in args_of(&n["value"]) {
        if is_nil(Some(a)) {
            continue;
        }
        match l {
            "title" | "subtitle" => _ = out.insert(l.into(), localized_node(a, what)?),
            "image" => {
                let ia = if st(a, "valueKind") == "InitCall" { args_of(&a["value"]) } else { vec![] };
                let set: Vec<&str> = ia.iter().filter(|(_, v)| !is_nil(Some(v))).map(|x| x.0).collect();
                ensure!(set == ["systemName"], "{what}: only DisplayRepresentation.Image(systemName:) is supported");
                let image = json!({"systemImageName": {"_0": literal(arg(&ia, "systemName").unwrap(), what)?}});
                out.insert("image".into(), image.clone());
                out.insert("imageV2".into(), image);
            }
            _ => bail!("{what}: unsupported DisplayRepresentation argument {l}"),
        }
    }
    Ok(Value::Object(out))
}

fn enumeration(e: &Value) -> Result<Value> {
    let name = st(e, "typeName");
    let (shown, _) = display_type_name(e)?;
    let reps = prop(e, "caseDisplayRepresentations")
        .filter(|r| st(r, "valueKind") == "Dictionary")
        .with_context(|| format!("{name}.caseDisplayRepresentations must be a compile-time constant dictionary"))?;
    let mut by_case = vec![];
    for item in reps["value"].as_array().into_iter().flatten() {
        ensure!(st(&item["key"], "valueKind") == "Enum", "{name}.caseDisplayRepresentations: keys must be enum cases");
        let c = st(&item["key"]["value"], "name");
        by_case.push((c, display_representation(&item["value"], &format!("{name}.{c}"))?));
    }
    let mut cases = vec![];
    for c in e["cases"].as_array().into_iter().flatten() {
        let rep = by_case.iter().rev().find(|(k, _)| *k == st(c, "name")).with_context(|| format!("{name}: case {} has no display representation", st(c, "name")))?;
        cases.push(json!({"displayRepresentation": rep.1, "identifier": c.get("rawValue").unwrap_or(&c["name"])}));
    }
    Ok(json!({
        "assistantDefinedSchemas": [], "availabilityAnnotations": availability(e)?, "cases": cases, "displayTypeName": shown, "effectiveBundleIdentifiers": [],
        "fullyQualifiedTypeName": name, "identifier": short(name), "isSystem": false, "mangledTypeName": e["mangledTypeName"], "mangledTypeNameByBundleIdentifier": {},
        "systemProtocolMetadata": [], "visibilityMetadata": visible(),
    }))
}

fn auto_shortcuts(m: &Module, provider: &Value) -> Result<Vec<Value>> {
    let what = format!("{}.appShortcuts", st(provider, "typeName"));
    let p = prop(provider, "appShortcuts").filter(|p| st(p, "valueKind") == "Builder").with_context(|| format!("{what} must be a compile-time constant builder expression"))?;
    let mut out = vec![];
    for member in p["value"]["members"].as_array().into_iter().flatten() {
        ensure!(st(member, "kind") == "buildExpression" && st(&member["element"], "valueKind") == "InitCall", "{what}: unsupported builder member {}", st(member, "kind"));
        let a = args_of(&member["element"]["value"]);
        let intent = arg(&a, "intent").context("no intent")?;
        ensure!(st(intent, "valueKind") == "InitCall" && intent["value"]["arguments"].as_array().is_none_or(|v| v.is_empty()), "{what}: AppShortcut intent must be a plain initializer");
        let ie = m.entry(st(intent, "type")).with_context(|| format!("{what}: intent {} is not in this module", st(intent, "type")))?;
        let phrases: Vec<Value> = arg(&a, "phrases").context("no phrases")?["value"].as_array().into_iter().flatten().map(|ph| Ok(localized(template(ph, &what)?))).collect::<Result<_>>()?;
        let img = arg(&a, "systemImageName");
        let mut sc = json!({"actionIdentifier": short(st(intent, "type")), "availabilityAnnotations": availability(ie)?, "phraseTemplates": phrases,
            "systemImageName": if is_nil(img) { String::new() } else { literal(img.unwrap(), &what)?.to_string() }});
        if !is_nil(arg(&a, "shortTitle")) {
            sc["shortTitle"] = localized_node(arg(&a, "shortTitle").unwrap(), &what)?;
        }
        let mut extra: Vec<&str> = a.iter().filter(|(k, v)| !is_nil(Some(v)) && !["intent", "phrases", "shortTitle", "systemImageName"].contains(k)).map(|x| x.0).collect();
        extra.sort();
        ensure!(extra.is_empty(), "{what}: unsupported AppShortcut arguments {extra:?}");
        out.push(sc);
    }
    Ok(out)
}

fn actions_data(m: &Module, xcode: &str, uts: &[(String, String)]) -> Result<Value> {
    let unsupported = "TransientAppEntity AppIntentsPackage AppUnionValue _AssistantIntentsProvider AssistantSchemaIntent AssistantSchemaEntity \
        AssistantSchemaEnum IndexedEntity";
    for e in &m.entries {
        if let Some(p) = unsupported.split_whitespace().map(|p| format!("AppIntents.{p}")).find(|p| Module::conforms(e, p)) {
            bail!("{}: {p} is not supported", st(e, "typeName"));
        }
    }
    let entities = m.of("AppIntents.AppEntity");
    let default_for: Vec<String> = entities.iter().map(|e| query_type(e)).collect::<Result<_>>()?;
    let providers = m.of("AppIntents.AppShortcutsProvider");
    ensure!(providers.len() <= 1, "more than one AppShortcutsProvider in the module");
    let by_short = |v: Vec<(String, Value)>| Value::Object(v.into_iter().collect());
    let mut data = json!({
        "actions": by_short(m.of("AppIntents.AppIntent").iter().map(|e| Ok((short(st(e, "typeName")).to_string(), action(m, e, uts)?))).collect::<Result<_>>()?),
        "assistantEntities": [], "assistantIntentNegativePhrases": [], "assistantIntents": [],
        "autoShortcuts": providers.first().map(|p| auto_shortcuts(m, p)).transpose()?.unwrap_or_default(),
        "entities": by_short(entities.iter().map(|e| Ok((short(st(e, "typeName")).to_string(), entity(m, e)?))).collect::<Result<_>>()?),
        "enums": m.of("AppIntents.AppEnum").iter().map(|e| enumeration(e)).collect::<Result<Vec<_>>>()?,
        "generator": {"name": "xcode-tools", "version": xcode}, "negativePhrases": [],
        "queries": by_short(m.of("AppIntents.EntityQuery").iter().map(|e| Ok((short(st(e, "typeName")).to_string(), query(e, &default_for)?))).collect::<Result<_>>()?),
        "shortcutTileColor": 14, "version": 1,
    });
    if let Some(p) = providers.first() {
        data["autoShortcutProviderMangledName"] = p["mangledTypeName"].clone();
        for l in ["shortcutTileColor", "negativePhrases"] {
            ensure!(prop(p, l).is_none(), "{}.{l} is not supported", st(p, "typeName"));
        }
    }
    Ok(data)
}

/// Swift JSONEncoder(.sortedKeys): compact, '/' escaped, UTF-8, integral doubles bare
fn swift_json(v: &Value) -> Vec<u8> {
    // serde_json's map is ordered by key (no preserve_order feature), as .sortedKeys orders them
    v.to_string().replace('/', "\\/").into_bytes()
}

// --- the App Shortcuts training model (root.ssu.yaml) ----------------------------------------------------------------

/// A YAML node with explicit key order
#[derive(Clone, Debug)]
enum Y {
    Map(Vec<(String, Y)>),
    List(Vec<Y>),
    Str(String),
}

fn ys(s: impl Into<String>) -> Y {
    Y::Str(s.into())
}

fn ymap(v: Vec<(&str, Y)>) -> Y {
    Y::Map(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn get<'a>(y: &'a Y, k: &str) -> Option<&'a Y> {
    match y {
        Y::Map(m) => m.iter().find(|(x, _)| x == k).map(|x| &x.1),
        _ => None,
    }
}

/// The languages with SiriSSUKitModel resources and the region each is spoken in by default (CLDR likely subtags)
const DEFAULT_REGION: [(&str, &str); 19] = [
    ("ar", "EG"),
    ("da", "DK"),
    ("de", "DE"),
    ("en", "US"),
    ("es", "ES"),
    ("fi", "FI"),
    ("fr", "FR"),
    ("he", "IL"),
    ("it", "IT"),
    ("ja", "JP"),
    ("ko", "KR"),
    ("ms", "MY"),
    ("nb", "NO"),
    ("nl", "NL"),
    ("pt", "BR"),
    ("ru", "RU"),
    ("sv", "SE"),
    ("th", "TH"),
    ("tr", "TR"),
];

/// A locale's SiriSSUKitModel resource of KIND (prefix, standardAppShortcutNegatives), as Xcode 27 picks it: the
/// locale's own file ("pt", "zh_CN"); for "en_GB" the language's; for a BCP 47 tag the language's only in its
/// default region ("pt-BR", "de-DE"; not "en-GB", "pt-PT", "zh-Hans")
fn resource_ref(res: &Path, kind: &str, locale: &str) -> Option<String> {
    let file = |n: &str| res.join(kind).join(format!("{n}.yaml")).is_file().then(|| format!("ssu://Resources/{kind}/{n}.yaml"));
    if let Some(f) = file(locale) {
        return Some(f);
    }
    if let Some((lang, _)) = locale.split_once('_') {
        return file(lang);
    }
    match locale.split_once('-') {
        Some((lang, region)) if DEFAULT_REGION.contains(&(lang, region)) => file(lang),
        _ => None,
    }
}

/// A strings table of a bundle's .lproj: compiled (binary / XML property list) or text; empty when there is none
fn strings_table(p: &Path) -> Result<plist::Dictionary> {
    let Ok(b) = std::fs::read(p) else { return Ok(Default::default()) };
    if let Ok(d) = plist::from_bytes::<plist::Dictionary>(&b) {
        return Ok(d);
    }
    let text = match b.as_slice() {
        [0xff, 0xfe, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        [0xfe, 0xff, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        _ => String::from_utf8_lossy(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)).into_owned(),
    };
    let v = crate::dev::pbxproj::parse(&format!("{{{text}}}")).with_context(|| p.display().to_string())?;
    Ok(v.into_dictionary().unwrap_or_default())
}

/// What App Shortcuts training reads for one locale
pub struct Locale {
    pub name: String,
    app_name: String,
    /// Localizable.strings (enum cases' and entities' names)
    names: plist::Dictionary,
    /// AppShortcuts.strings (phrases)
    phrases: plist::Dictionary,
    prefix: Option<String>,
    negatives: Option<String>,
}

impl Locale {
    /// LOCALE of a bundle: its LPROJ dir's strings (when the bundle has one), APP_NAME unless InfoPlist.strings names it
    pub fn read(name: &str, lproj: Option<&Path>, app_name: &str, res: &Path) -> Result<Locale> {
        let table = |t: &str| lproj.map(|d| strings_table(&d.join(t))).transpose().map(Option::unwrap_or_default);
        let info = table("InfoPlist.strings")?;
        let s = |k: &str| info.get(k).and_then(plist::Value::as_string).filter(|v| !v.is_empty());
        Ok(Locale {
            name: name.to_string(),
            app_name: s("CFBundleDisplayName").or(s("CFBundleName")).unwrap_or(app_name).to_string(),
            names: table("Localizable.strings")?,
            phrases: table("AppShortcuts.strings")?,
            prefix: resource_ref(res, "prefix", name),
            negatives: resource_ref(res, "standardAppShortcutNegatives", name),
        })
    }

    fn name_of(&self, key: &str) -> String {
        self.names.get(key).and_then(plist::Value::as_string).unwrap_or(key).to_string()
    }

    /// A shortcut's phrases in this locale: the ones AppShortcuts.strings translates, else all of them as written
    fn phrases(&self, keys: &[&str]) -> Vec<String> {
        let t: Vec<String> = keys.iter().filter_map(|k| self.phrases.get(*k).and_then(plist::Value::as_string)).map(String::from).collect();
        if t.is_empty() { keys.iter().map(|k| k.to_string()).collect() } else { t }
    }
}

/// The entity and enum parameters of an action: (parameter name, variable name, its names' keys)
fn shortcut_parameters(data: &Value, aid: &str) -> Result<Vec<(String, String, Vec<String>)>> {
    let mut out = vec![];
    for p in data["actions"][aid]["parameters"].as_array().into_iter().flatten() {
        let vt = &p["valueType"];
        let (var, keys) = if let Some(e) = vt.get("entity") {
            let n = st(&e["wrapper"], "typeName").to_string();
            let k = vec![st(&data["entities"][&n]["displayTypeName"], "key").to_string()];
            (n, k)
        } else if let Some(e) = vt.get("linkEnumeration") {
            let n = st(&e["wrapper"], "identifier").to_string();
            let en = data["enums"].as_array().into_iter().flatten().find(|e| e["identifier"] == n.as_str()).context("enum")?;
            (n, en["cases"].as_array().into_iter().flatten().map(|c| st(&c["displayRepresentation"]["title"], "key").to_string()).collect())
        } else {
            continue;
        };
        out.push((st(p, "name").to_string(), var, keys));
    }
    Ok(out)
}

fn phrase_keys(sc: &Value) -> Vec<&str> {
    sc["phraseTemplates"].as_array().into_iter().flatten().map(|ph| st(ph, "key")).collect()
}

/// None when there are no App Shortcuts (Xcode: "No AppShortcuts found - Skipping."). LOCALES in the order the model
/// lists them; the lines Xcode logs while it builds the model
fn ssu_model(data: &Value, bundle_id: &str, locales: &[Locale]) -> Result<Option<(Y, Vec<String>)>> {
    let shortcuts = data["autoShortcuts"].as_array().cloned().unwrap_or_default();
    if shortcuts.is_empty() {
        return Ok(None);
    }
    let mut log = vec![];
    // (variable, its names' keys) in first-use order (Xcode's Swift hash order varies between its runs)
    let mut params: Vec<(String, Vec<String>)> = vec![];
    let slot = regex_lite::Regex::new(r"\$\{([^}]*)\}").unwrap();
    let mut intents = vec![];
    for (i, sc) in shortcuts.iter().enumerate() {
        let aid = st(sc, "actionIdentifier");
        let by_name = shortcut_parameters(data, aid)?;
        for (_, var, keys) in &by_name {
            if !params.iter().any(|p| &p.0 == var) {
                params.push((var.clone(), keys.clone()));
            }
        }
        let template = |phrase: &str| -> Result<String> {
            let mut text = String::new();
            let mut last = 0;
            for c in slot.captures_iter(phrase) {
                let m = c.get(0).unwrap();
                text += &phrase[last..m.start()];
                let k = &c[1];
                text += &if k == "applicationName" {
                    "${+applicationName}".to_string()
                } else {
                    format!("${{{}}}", by_name.iter().find(|b| b.0 == k).with_context(|| format!("{aid}: phrase parameter {k} is not an entity or enum parameter"))?.1)
                };
                last = m.end();
            }
            Ok(text + &phrase[last..])
        };
        let mut corpus = vec![];
        for l in locales {
            let texts = l.phrases(&phrase_keys(sc)).iter().map(|p| template(p)).collect::<Result<Vec<_>>>()?;
            log.push(format!("Training '{}' for {}", texts.join("|"), l.name));
            let utterances = texts.into_iter().map(|t| ys(if l.prefix.is_some() { format!("{{${{+prefix}} }}{t}") } else { t })).collect();
            corpus.push(ymap(vec![("locale", ys(&l.name)), ("utterances", Y::List(utterances))]));
        }
        intents.push(ymap(vec![("metadata", ymap(vec![("name", ys(format!("{aid}_{i}"))), ("title", ys(st(&data["actions"][aid]["title"], "key")))])), ("corpuses", ymap(vec![("training", Y::List(corpus))]))]));
    }
    // (the app's own negative phrases: the metadata has none)
    log.extend(locales.iter().map(|l| format!("Training Negative Phrases '' for {}", l.name)));
    let negative = |l: &Locale| match (&l.negatives, &l.prefix) {
        (None, _) => vec![],
        (Some(_), Some(_)) => vec![ys("{${+prefix} }${+standardAppShortcutNegatives}")],
        (Some(_), None) => vec![ys("${+standardAppShortcutNegatives}")],
    };
    let ncorpus = locales.iter().map(|l| ymap(vec![("locale", ys(&l.name)), ("utterances", Y::List(negative(l)))])).collect();
    intents.push(ymap(vec![("metadata", ymap(vec![("name", ys("+negative"))])), ("corpuses", ymap(vec![("training", Y::List(ncorpus))]))]));
    let mut model = vec![("apiVersion", ys("ssu/v1")), ("nlu", ymap(vec![("shortcuts", ymap(vec![("bundleIdentifier", ys(bundle_id)), ("intents", Y::List(intents))]))]))];
    if !locales.is_empty() {
        let def = |l: &Locale, syn: Y| ymap(vec![("locale", ys(&l.name)), ("synomyms", syn)]);
        let var = |name: &str, kind: &str, defs: Vec<Y>| ymap(vec![("name", ys(name)), ("type", ys(kind)), ("definitions", Y::List(defs))]);
        log.extend(locales.iter().map(|l| format!("Application name '{}' for {}", l.app_name, l.name)));
        let mut vars = vec![var("+applicationName", "ssu/expansion", locales.iter().map(|l| def(l, Y::List(vec![ys(&l.app_name)]))).collect())];
        for (n, keys) in &params {
            vars.push(var(n, "ssu/parameter", locales.iter().map(|l| def(l, Y::List(keys.iter().map(|k| ys(l.name_of(k))).collect()))).collect()));
        }
        // the resources' definitions by locale name
        let mut sorted: Vec<&Locale> = locales.iter().collect();
        sorted.sort_by(|a, b| a.name.cmp(&b.name));
        for (name, pick) in [("+prefix", (|l: &Locale| l.prefix.clone()) as fn(&Locale) -> Option<String>), ("+standardAppShortcutNegatives", |l: &Locale| l.negatives.clone())] {
            let defs: Vec<Y> = sorted.iter().filter_map(|l| pick(l).map(|r| def(l, ymap(vec![("$ref", ys(r))])))).collect();
            if !defs.is_empty() {
                vars.push(var(name, "ssu/expansion", defs));
            }
        }
        model.push(("variables", Y::List(vars)));
    }
    Ok(Some((ymap(model), log)))
}

/// One locale's model, as Xcode makes it from the bundle's: the corpuses and definitions of the other locales left out.
/// A variable only other locales define stays, without definitions (Base's model in a bundle with en and fr names
/// +prefix): Xcode 27.3's archive names for Base and en-GB
fn locale_model(y: &Y, locale: &str) -> Y {
    match y {
        Y::Map(m) => Y::Map(m.iter().map(|(k, v)| (k.clone(), locale_model(v, locale))).collect()),
        Y::List(l) => Y::List(l.iter().filter(|x| !matches!(get(x, "locale"), Some(Y::Str(s)) if s != locale)).map(|x| locale_model(x, locale)).collect()),
        s => s.clone(),
    }
}

/// 'path.to.key=value' lines; the MD5 of them, newline-joined, names the NLU archive
fn flatten(y: &Y, path: &str, out: &mut Vec<String>) {
    match y {
        Y::Map(m) => m.iter().for_each(|(k, v)| flatten(v, &format!("{path}{k}."), out)),
        Y::List(l) => l.iter().enumerate().for_each(|(i, v)| flatten(v, &format!("{path}{i}."), out)),
        Y::Str(s) => out.push(format!("{}={s}", &path[..path.len() - 1])),
    }
}

fn model_hash(y: &Y) -> String {
    let mut lines = vec![];
    flatten(y, "", &mut lines);
    format!("{:x}", <md5::Md5 as md5::Digest>::digest(lines.join("\n").as_bytes()))
}

/// A string as Yams (libyaml) writes it: plain, single-quoted, or double-quoted with escapes
fn yaml_scalar(s: &str) -> String {
    let printable = |c: char| matches!(c as u32, 0x0A | 0x20..=0x7E | 0xA0..=0xD7FF) || (matches!(c as u32, 0xE000..=0xFFFD) && c != '\u{FEFF}');
    if s.chars().any(|c| !printable(c) || matches!(c, '\n' | '\u{85}' | '\u{2028}' | '\u{2029}')) {
        let mut out = String::from("\"");
        for c in s.chars() {
            // libyaml's escapes: (character, letter)
            let esc = "\x000\u{7}a\u{8}b\tt\nn\u{b}v\u{c}f\rr\u{1b}e\"\"\\\\\u{85}N\u{a0}_\u{2028}L\u{2029}P".chars().collect::<Vec<_>>();
            let esc = esc.chunks(2).find(|p| p[0] == c).map(|p| p[1]);
            match esc {
                Some(e) => out += &format!("\\{e}"),
                None if printable(c) => out.push(c),
                None if (c as u32) <= 0xff => out += &format!("\\x{:02X}", c as u32),
                None if (c as u32) <= 0xffff => out += &format!("\\u{:04X}", c as u32),
                None => out += &format!("\\U{:08X}", c as u32),
            }
        }
        return out + "\"";
    }
    // libyaml's implicit resolvers: a plain scalar any of them matches would read back as another type
    static RESOLVERS: std::sync::OnceLock<Vec<regex_lite::Regex>> = std::sync::OnceLock::new();
    let resolvers = RESOLVERS.get_or_init(|| {
        [
        r"^(?:yes|Yes|YES|no|No|NO|true|True|TRUE|false|False|FALSE|on|On|ON|off|Off|OFF)$",
        r"^(?:[-+]?0b[0-1_]+|[-+]?0o?[0-7_]+|[-+]?(?:0|[1-9][0-9_]*)|[-+]?0x[0-9a-fA-F_]+|[-+]?[1-9][0-9_]*(?::[0-5]?[0-9])+)$",
        r"^(?:[-+]?(?:[0-9][0-9_]*)(?:\.[0-9_]*)?(?:[eE][-+]?[0-9]+)?|\.[0-9_]+(?:[eE][-+][0-9]+)?|[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+\.[0-9_]*|[-+]?\.(?:inf|Inf|INF)|\.(?:nan|NaN|NAN))$",
        r"^(?:<<)$",
        r"^(?:~|null|Null|NULL|)$",
        r"^(?:[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]|[0-9][0-9][0-9][0-9]-[0-9][0-9]?-[0-9][0-9]?(?:[Tt]|[ \t]+)[0-9][0-9]?:[0-9][0-9]:[0-9][0-9](?:\.[0-9]*)?(?:[ \t]*(?:Z|[-+][0-9][0-9]?(?::[0-9][0-9])?))?)$",
        r"^(?:=)$",
        ]
        .map(|r| regex_lite::Regex::new(r).unwrap())
        .into()
    });
    let c: Vec<char> = s.chars().collect();
    let mut plain = !s.is_empty() && !resolvers.iter().any(|r| r.is_match(s)) && !(s.starts_with("---") || s.starts_with("...") || c[0] == ' ' || c[c.len() - 1] == ' ');
    for i in 0..if plain { c.len() } else { 0 } {
        let ws_after = i + 1 == c.len() || matches!(c[i + 1], ' ' | '\t');
        if (i == 0 && ("#,[]{}&*!|>'\"%@`".contains(c[i]) || ("?:-".contains(c[i]) && ws_after))) || (i > 0 && ((c[i] == ':' && ws_after) || (c[i] == '#' && matches!(c[i - 1], ' ' | '\t')))) {
            plain = false;
        }
    }
    if plain {
        s.into()
    } else {
        format!("'{}'", s.replace('\'', "''"))
    }
}

/// Yams' output: block style, indent 2, indentless sequences, no folding
fn yaml_dump(y: &Y) -> String {
    fn mapping(pairs: &[(String, Y)], indent: usize, first_lead: Option<String>, lines: &mut Vec<String>) {
        for (i, (k, v)) in pairs.iter().enumerate() {
            let lead = match (&first_lead, i) {
                (Some(l), 0) => l.clone(),
                _ => " ".repeat(indent),
            };
            node(v, indent, format!("{lead}{}:", yaml_scalar(k)), lines);
        }
    }
    fn node(v: &Y, indent: usize, head: String, lines: &mut Vec<String>) {
        match v {
            Y::Map(m) if !m.is_empty() => {
                lines.push(head);
                mapping(m, indent + 2, None, lines);
            }
            Y::Map(_) => lines.push(head + " []"),
            Y::List(l) if l.is_empty() => lines.push(head + " []"),
            Y::List(l) => {
                lines.push(head);
                for item in l {
                    match item {
                        Y::Map(m) if !m.is_empty() => mapping(m, indent + 2, Some(format!("{}- ", " ".repeat(indent))), lines),
                        Y::Str(s) => lines.push(format!("{}- {}", " ".repeat(indent), yaml_scalar(s))),
                        _ => lines.push(format!("{}- []", " ".repeat(indent))),
                    }
                }
            }
            Y::Str(s) => lines.push(format!("{head} {}", yaml_scalar(s))),
        }
    }
    let mut lines = vec![];
    if let Y::Map(m) = y {
        mapping(m, 0, None, &mut lines);
    }
    lines.join("\n") + "\n"
}

// --- the NLU archive: every phrase expanded into a FlatBuffer, LZFSE-compressed --------------------------------------

/// A YAML flow scalar as libyaml reads it: plain (trimmed), 'single' or "double" quoted (escapes)
fn yaml_value(s: &str) -> Result<String> {
    let s = s.trim();
    if let Some(q) = s.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')) {
        return Ok(q.replace("''", "'"));
    }
    let Some(q) = s.strip_prefix('"').and_then(|x| x.strip_suffix('"')) else { return Ok(s.to_string()) };
    let (mut out, mut it) = (String::new(), q.chars());
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let hex = |it: &mut std::str::Chars, n: usize| -> Result<char> {
            let h: String = it.by_ref().take(n).collect();
            u32::from_str_radix(&h, 16).ok().and_then(char::from_u32).with_context(|| format!("bad escape in {s}"))
        };
        out.push(match it.next() {
            Some('x') => hex(&mut it, 2)?,
            Some('u') => hex(&mut it, 4)?,
            Some('U') => hex(&mut it, 8)?,
            Some('n') => '\n',
            Some('t') => '\t',
            Some('0') => '\0',
            Some(c @ ('"' | '\\' | '/' | ' ')) => c,
            c => bail!("unsupported escape \\{} in {s}", c.unwrap_or(' ')),
        });
    }
    Ok(out)
}

fn load_resource_list(res: &Path, r: &str) -> Result<Vec<String>> {
    let p = res.join(r.strip_prefix("ssu://Resources/").unwrap_or(r));
    let mut out = vec![];
    for line in std::fs::read_to_string(&p).with_context(|| p.display().to_string())?.lines() {
        if let Some(x) = line.strip_prefix("- ") {
            out.push(yaml_value(x).with_context(|| p.display().to_string())?);
        } else {
            ensure!(line.trim().is_empty(), "{}: unsupported resource line {line:?}", p.display());
        }
    }
    Ok(out)
}

/// '{${+prefix} }Open ${X} in ${+applicationName}' -> every string; the leftmost slot varies slowest
fn expand(t: &str, vars: &[(String, Vec<String>)]) -> Result<Vec<String>> {
    let b = t.as_bytes();
    let mut parts: Vec<Vec<String>> = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i..].starts_with(b"${") {
            let j = i + t[i..].find('}').context("unclosed ${")?;
            let name = &t[i + 2..j];
            let syn = &vars.iter().find(|v| v.0 == name).with_context(|| format!("undefined SSU variable {name}"))?.1;
            // (a value goes in trimmed; the template's own spaces stay)
            parts.push(syn.iter().map(|s| expand(s.trim(), vars)).collect::<Result<Vec<_>>>()?.concat());
            i = j + 1;
        } else if b[i] == b'{' {
            let (mut depth, mut j) = (1, i + 1);
            while depth > 0 {
                ensure!(j < b.len(), "unbalanced braces in {t:?}");
                if b[j..].starts_with(b"${") {
                    j += t[j..].find('}').context("unclosed ${")? + 1;
                    continue;
                }
                depth += match b[j] {
                    b'{' => 1,
                    b'}' => -1,
                    _ => 0,
                };
                j += 1;
            }
            let mut alt = vec![String::new()];
            alt.extend(expand(&t[i + 1..j - 1], vars)?);
            parts.push(alt);
            i = j;
        } else {
            let mut j = i;
            while j < b.len() && b[j] != b'{' && !b[j..].starts_with(b"${") {
                j += 1;
            }
            parts.push(vec![t[i..j].to_string()]);
            i = j;
        }
    }
    let mut out = vec![String::new()];
    for alts in parts {
        out = out.iter().flat_map(|a| alts.iter().map(move |b| format!("{a}{b}"))).collect();
    }
    Ok(out)
}

/// Back to front, with the reference C++ FlatBufferBuilder's alignment and vtable sharing
struct Fbb {
    /// reversed: buf[0] is the finished buffer's last byte
    buf: Vec<u8>,
    minalign: usize,
    vtables: Vec<usize>,
}

enum F {
    Off(usize),
    U8(u8),
    U16(u16),
    I64(i64),
}

impl Fbb {
    fn pad(&mut self, n: usize) {
        self.buf.resize(self.buf.len() + n, 0);
    }
    fn align(&mut self, n: usize) {
        self.minalign = self.minalign.max(n);
        self.pad((n - self.buf.len() % n) % n);
    }
    fn prealign(&mut self, len: usize, n: usize) {
        self.minalign = self.minalign.max(n);
        self.pad((n - (self.buf.len() + len) % n) % n);
    }
    fn push(&mut self, d: &[u8]) {
        self.buf.extend(d.iter().rev());
    }
    fn scalar(&mut self, d: &[u8]) -> usize {
        self.align(d.len());
        self.push(d);
        self.buf.len()
    }
    fn refer(&mut self, off: usize) -> u32 {
        self.align(4);
        (self.buf.len() - off + 4) as u32
    }
    fn string(&mut self, s: &str) -> usize {
        self.prealign(s.len() + 1, 4);
        self.pad(1);
        self.push(s.as_bytes());
        self.scalar(&(s.len() as u32).to_le_bytes())
    }
    fn vector(&mut self, offs: &[usize]) -> usize {
        self.prealign(offs.len() * 4, 4);
        for &o in offs.iter().rev() {
            let r = self.refer(o);
            self.scalar(&r.to_le_bytes());
        }
        self.scalar(&(offs.len() as u32).to_le_bytes())
    }
    /// fields: (field id, value) in the order they are added
    fn table(&mut self, fields: &[(usize, F)]) -> usize {
        let start = self.buf.len();
        let mut locs = vec![];
        for (id, f) in fields {
            let loc = match f {
                F::Off(o) => {
                    let r = self.refer(*o);
                    self.scalar(&r.to_le_bytes())
                }
                F::U8(v) => self.scalar(&[*v]),
                F::U16(v) => self.scalar(&v.to_le_bytes()),
                F::I64(v) => self.scalar(&v.to_le_bytes()),
            };
            locs.push((*id, loc));
        }
        let table = self.scalar(&0i32.to_le_bytes());
        let mut slots = vec![0u16; locs.iter().map(|l| l.0).max().unwrap_or(0) + 1];
        for (id, loc) in locs {
            slots[id] = (table - loc) as u16;
        }
        let mut vt: Vec<u8> = vec![];
        for v in [(4 + 2 * slots.len()) as u16, (table - start) as u16].into_iter().chain(slots) {
            vt.extend(v.to_le_bytes());
        }
        let rev: Vec<u8> = vt.iter().rev().copied().collect();
        let used = self.vtables.iter().copied().find(|&p| p >= rev.len() && self.buf[p - rev.len()..p] == rev[..]);
        let used = used.unwrap_or_else(|| {
            self.push(&vt);
            self.vtables.push(self.buf.len());
            self.buf.len()
        });
        let soff = (used as i64 - table as i64) as i32;
        let b = soff.to_le_bytes();
        self.buf[table - 4..table].copy_from_slice(&[b[3], b[2], b[1], b[0]]);
        table
    }
    fn finish(mut self, root: usize) -> Vec<u8> {
        let m = self.minalign;
        self.prealign(4, m);
        let r = self.refer(root);
        self.scalar(&r.to_le_bytes());
        self.buf.reverse();
        self.buf
    }
}

fn nlu_archive(model: &Y, res: &Path, timestamp: i64, hash: &str) -> Result<Vec<u8>> {
    let (mut vars, mut kinds, mut locale) = (vec![], vec![], String::new());
    if let Some(Y::List(vs)) = get(model, "variables") {
        for v in vs {
            let def = match get(v, "definitions") {
                Some(Y::List(d)) => match d.first() {
                    Some(d) => d,
                    // (defined for other locales only)
                    None => continue,
                },
                _ => bail!("a variable without definitions"),
            };
            if let Some(Y::Str(l)) = get(def, "locale") {
                locale = l.clone();
            }
            let syn = match get(def, "synomyms") {
                Some(Y::List(l)) => l.iter().filter_map(|s| if let Y::Str(s) = s { Some(s.clone()) } else { None }).collect(),
                Some(m @ Y::Map(_)) => match get(m, "$ref") {
                    Some(Y::Str(r)) => load_resource_list(res, r)?,
                    _ => bail!("a resource reference without $ref"),
                },
                _ => vec![],
            };
            let (Some(Y::Str(name)), Some(Y::Str(kind))) = (get(v, "name"), get(v, "type")) else { bail!("a variable without a name or type") };
            vars.push((name.clone(), syn));
            kinds.push((name.clone(), kind.clone()));
        }
    }
    let shortcuts = get(model, "nlu").and_then(|n| get(n, "shortcuts")).context("no nlu.shortcuts")?;
    let mut b = Fbb { buf: vec![], minalign: 1, vtables: vec![] };
    let dv = b.string(hash);
    let ud = b.vector(&[]);
    let ev = b.string("1.0");
    let metadata = b.table(&[(0, F::Off(dv)), (1, F::I64(timestamp)), (2, F::Off(ud)), (3, F::Off(ev))]);
    let loc = b.string(&locale);
    let examples = |b: &mut Fbb, us: &[String]| -> Result<usize> {
        let mut out = vec![];
        for u in us {
            for text in expand(u, &vars)? {
                let s = b.string(&text);
                let inner = b.table(&[(0, F::Off(s))]);
                out.push(b.table(&[(0, F::U8(1)), (1, F::Off(inner))]));
            }
        }
        Ok(b.vector(&out))
    };
    let Some(Y::Str(bid)) = get(shortcuts, "bundleIdentifier") else { bail!("no bundleIdentifier") };
    let group_name = b.string(bid);
    let (mut positives, mut negative) = (vec![], vec![]);
    let slot = regex_lite::Regex::new(r"\$\{([^}]*)\}").unwrap();
    for intent in match get(shortcuts, "intents") {
        Some(Y::List(l)) => l.as_slice(),
        _ => &[],
    } {
        let name = match get(intent, "metadata").and_then(|m| get(m, "name")) {
            Some(Y::Str(n)) => n.clone(),
            _ => bail!("an intent without a name"),
        };
        let utterances: Vec<String> = match get(intent, "corpuses").and_then(|c| get(c, "training")) {
            Some(Y::List(t)) if !t.is_empty() => match get(&t[0], "utterances") {
                Some(Y::List(u)) => u.iter().filter_map(|x| if let Y::Str(s) = x { Some(s.clone()) } else { None }).collect(),
                _ => vec![],
            },
            _ => vec![],
        };
        if name == "+negative" {
            negative = utterances;
            continue;
        }
        let n = b.string(&name);
        let mut used: Vec<String> = vec![];
        for u in &utterances {
            for c in slot.captures_iter(u) {
                if kinds.iter().any(|(k, t)| k == &c[1] && t == "ssu/parameter") && !used.iter().any(|x| x == &c[1]) {
                    used.push(c[1].to_string());
                }
            }
        }
        let mut params = vec![];
        for v in &used {
            let pn = b.string(v);
            let first = vars.iter().find(|x| &x.0 == v).and_then(|x| x.1.first()).cloned().unwrap_or_default();
            let pv = b.string(&first);
            params.push(b.table(&[(0, F::Off(pn)), (1, F::Off(pv))]));
        }
        let pvec = b.vector(&params);
        let evec = examples(&mut b, &utterances)?;
        positives.push(b.table(&[(0, F::Off(n)), (1, F::Off(pvec)), (2, F::Off(evec))]));
    }
    let intents = b.vector(&positives);
    let negatives = examples(&mut b, &negative)?;
    let group = b.table(&[(0, F::Off(group_name)), (1, F::Off(intents)), (2, F::Off(negatives))]);
    let groups = b.vector(&[group]);
    let category = b.table(&[(1, F::Off(groups))]);
    let cats = b.vector(&[category]);
    let root = b.table(&[(0, F::U16(1)), (1, F::Off(metadata)), (2, F::Off(loc)), (3, F::Off(cats))]);
    Ok(b.finish(root))
}

fn lzfse_compress(src: &[u8]) -> Result<Vec<u8>> {
    let mut out = vec![0u8; src.len() + 4096];
    let n = lzfse::encode_buffer(src, &mut out).map_err(|e| anyhow::anyhow!("lzfse: {e:?}"))?;
    out.truncate(n);
    Ok(out)
}

// --- inputs and the run ----------------------------------------------------------------------------------------------

/// A Mach-O (thin or fat) that loads AppIntents.framework, itself or through the debug dylib a Debug build's stub
/// executable loads (ENABLE_DEBUG_DYLIB: "@rpath/<name>.debug.dylib" beside it)
fn links_app_intents(bin: &Path) -> Result<bool> {
    let d = std::fs::read(bin)?;
    let mut debug_dylib = None;
    // each slice's offset (0 for an entry cut short); a thin file is its own slice
    let bases: Vec<usize> = match Fat::parse(&d) {
        Some(fat) => (0..fat.count.unwrap_or(0))
            .map(|i| {
                let o = 8 + i * fat.entry + 8;
                if fat.wide { be64(&d, o).map(|v| v as usize) } else { be32(&d, o).map(|v| v as usize) }.unwrap_or(0)
            })
            .collect(),
        None => vec![0],
    };
    for base in bases {
        let img = d.get(base..).unwrap_or_default();
        ensure!(matches!(le32(img, 0), Some(MH_MAGIC_64 | MH_MAGIC)), "{}: not a Mach-O file", bin.display());
        let Some(mut cmds) = LoadCommands::new(img) else { continue };
        for c in cmds.by_ref() {
            if [0xc, 0x18, 0x1f, 0x23].contains(&(c.cmd & 0x7fff_ffff)) {
                let s = c.off + le32(img, c.off + 8).unwrap_or(0) as usize;
                let name = img.get(s..c.off + c.size).unwrap_or_default();
                let name = &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())];
                if memchr::memmem::find(name, b"/AppIntents.framework/").is_some() {
                    return Ok(true);
                }
                if name.ends_with(b".debug.dylib") {
                    debug_dylib = name.rsplit(|&c| c == b'/').next().map(|n| bin.with_file_name(String::from_utf8_lossy(n).as_ref()));
                }
            }
            ensure!(c.size > 0, "{}: a zero-size load command", bin.display());
        }
        // a command header past the end reads as a zero size
        ensure!(cmds.left == 0, "{}: a zero-size load command", bin.display());
    }
    match debug_dylib.filter(|p| p != bin && p.is_file()) {
        Some(p) => links_app_intents(&p),
        None => Ok(false),
    }
}

fn write_file(p: &Path, b: &[u8]) -> Result<()> {
    std::fs::create_dir_all(p.parent().unwrap())?;
    std::fs::write(p, b).with_context(|| p.display().to_string())
}

/// What appintentsmetadataprocessor found for a module
pub enum Extraction {
    /// the binary does not load AppIntents
    Skipped,
    /// nothing App Intents reads
    Empty,
    /// the metadata, and where the module's App Shortcuts are declared (file, line)
    Found(Value, Option<(String, i64)>),
}

pub const SKIPPED: &str = "warning: Metadata extraction skipped, no AppIntents.framework dependency found";
pub const EMPTY: &str = "Extracted no relevant App Intents symbols, skipping writing output";

/// The module's App Intents metadata from its const values
pub fn extract(o: &Opts) -> Result<Extraction> {
    if let (Some(b), false) = (&o.binary_file, o.force) {
        if !links_app_intents(b)? {
            return Ok(Extraction::Skipped);
        }
    }
    let mut paths = o.const_values.clone();
    for l in &o.lists {
        paths.extend(std::fs::read_to_string(l)?.lines().filter(|l| !l.trim().is_empty()).map(|l| PathBuf::from(l.replace('\\', ""))));
    }
    ensure!(!paths.is_empty(), "no .swiftconstvalues for module {} (build with -emit-const-values -const-gather-protocols-list)", o.module_name);
    let mut entries: Vec<Value> = vec![];
    for p in &paths {
        let v: Vec<Value> = serde_json::from_slice(&std::fs::read(p).with_context(|| p.display().to_string())?).with_context(|| p.display().to_string())?;
        for e in v {
            ensure!(!entries.iter().any(|x| x["typeName"] == e["typeName"]), "{} appears in more than one const values file", st(&e, "typeName"));
            entries.push(e);
        }
    }
    let foreign: Vec<&str> = entries.iter().map(|e| st(e, "typeName")).filter(|t| !t.starts_with(&format!("{}.", o.module_name))).take(3).collect();
    ensure!(foreign.is_empty(), "const values are not from module {}: {foreign:?}", o.module_name);
    let m = Module { entries };
    let data = actions_data(&m, &o.xcode_version, &uttypes(o.sdk_root.as_deref()))?;
    if ["actions", "entities", "queries", "enums", "autoShortcuts"].iter().all(|k| count(&data, k) == 0) {
        return Ok(Extraction::Empty);
    }
    let at = m.of("AppIntents.AppShortcutsProvider").first().and_then(|p| prop(p, "appShortcuts")).map(|p| (st(p, "file").to_string(), p["line"].as_i64().unwrap_or(0)));
    Ok(Extraction::Found(data, at))
}

fn count(data: &Value, k: &str) -> usize {
    data[k].as_object().map(|x| x.len()).or(data[k].as_array().map(|x| x.len())).unwrap_or(0)
}

/// ROOT (a Metadata.appintents): extract.actionsdata and version.json
pub fn write_metadata(root: &Path, data: &Value, xcode_version: &str) -> Result<()> {
    write_file(&root.join("extract.actionsdata"), &swift_json(data))?;
    write_file(&root.join("version.json"), format!("{{\n  \"toolsVersion\" : \"{xcode_version}\",\n  \"version\" : \"3.0\"\n}}").as_bytes())
}

/// A value as Foundation's JSONSerialization writes it pretty-printed with sorted keys
fn apple_pretty(v: &Value, depth: usize, out: &mut String) {
    let (pad, end) = ("  ".repeat(depth + 1), "  ".repeat(depth));
    let items: Vec<(Option<&String>, &Value)> = match v {
        Value::Object(m) => m.iter().map(|(k, v)| (Some(k), v)).collect(),
        Value::Array(a) => a.iter().map(|v| (None, v)).collect(),
        v => return out.push_str(&v.to_string().replace('/', "\\/")),
    };
    let (open, close) = if v.is_object() { ("{\n", '}') } else { ("[\n", ']') };
    out.push_str(open);
    if items.is_empty() {
        out.push('\n');
    }
    for (i, (k, x)) in items.iter().enumerate() {
        out.push_str(&pad);
        if let Some(k) = k {
            out.push_str(&Value::from(k.as_str()).to_string().replace('/', "\\/"));
            out.push_str(" : ");
        }
        apple_pretty(x, depth + 1, out);
        out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
    }
    out.push_str(&end);
    out.push(close);
}

/// ExtractedAppShortcutsMetadata.stringsdata: the App Shortcuts' phrases for string catalogs (AppShortcuts.xcstrings),
/// from the metadata and where the shortcuts are declared; an empty table without them
pub fn stringsdata(data: Option<&Value>, at: Option<&(String, i64)>) -> Result<Vec<u8>> {
    let shortcuts = data.and_then(|d| d["autoShortcuts"].as_array()).filter(|a| !a.is_empty());
    let v = match (data, shortcuts, at) {
        (Some(data), Some(shortcuts), Some((file, line))) => {
            let mut table = vec![];
            for (i, sc) in shortcuts.iter().enumerate() {
                let aid = st(sc, "actionIdentifier");
                let params = shortcut_parameters(data, aid)?;
                let keys = phrase_keys(sc);
                table.push(json!({
                    "appShortcutMetadata": [{
                        "actionIdentifier": aid, "index": i,
                        "parameterDisplayRepresentations": params.iter().map(|(_, v, k)| (v.clone(), json!(k))).collect::<Map<_, _>>(),
                        "parameterTypes": params.iter().map(|(n, v, _)| (n.clone(), json!(v))).collect::<Map<_, _>>(),
                        "title": st(&data["actions"][aid]["title"], "key"),
                    }],
                    "key": keys.first().copied().unwrap_or_default(), "location": {"startingColumn": 0, "startingLine": line}, "values": keys,
                }));
            }
            json!({"source": file, "tables": {"AppShortcuts": table}, "version": 2})
        }
        _ => json!({"source": "ExtractedAppShortcutsMetadata", "tables": {}, "version": 2}),
    };
    let mut out = String::new();
    apple_pretty(&v, 0, &mut out);
    Ok(out.into_bytes())
}

/// appshortcutstringsprocessor: an App Shortcuts string catalog (AppShortcuts.xcstrings) checked against the module's
/// metadata, as Xcode 27.3's tool reports it: each translation of a phrase (the source language's is the phrase itself,
/// not checked) names ${applicationName} and, besides it, only AppEntity or AppEnum parameters of the shortcut's
/// intent; a key no App Shortcut uses is a warning. One entry per line of the catalog that names the key, `success`
/// last when nothing is an error. Whether it passed, and the tool's output. An error for what it does not reproduce
/// (variations, substitutions)
pub fn check_shortcut_strings(data: &Value, catalog: &Path) -> Result<(bool, Vec<u8>)> {
    let text = std::fs::read_to_string(catalog).with_context(|| catalog.display().to_string())?;
    let cat: Value = serde_json::from_str(&text).with_context(|| catalog.display().to_string())?;
    let source = st(&cat, "sourceLanguage");
    // each phrase key and its intent
    let phrases: Vec<(&str, &str)> = data["autoShortcuts"].as_array().into_iter().flatten().flat_map(|sc| phrase_keys(sc).into_iter().map(|k| (k, st(sc, "actionIdentifier")))).collect();
    let slot = regex_lite::Regex::new(r"\$\{([^}]*)\}").unwrap();
    let (mut out, mut ok) = (vec![], true);
    for (key, entry) in cat["strings"].as_object().into_iter().flatten() {
        let quoted = serde_json::to_string(key)?;
        let lines: Vec<usize> = text.lines().enumerate().filter(|(_, l)| l.contains(&quoted)).map(|(i, _)| i + 1).collect();
        ensure!(!lines.is_empty(), "{}: {key:?} is not written as Xcode writes it", catalog.display());
        let phrase = phrases.iter().find(|p| p.0 == key);
        for (lang, l) in entry["localizations"].as_object().into_iter().flatten().filter(|(lang, _)| *lang != source) {
            ensure!(l.get("variations").is_none() && l.get("substitutions").is_none(), "{}: {key:?} in {lang}: variations are not reproduced", catalog.display());
            let mut problems = vec![];
            match phrase {
                None => problems.push(("warning", "This phrase is not used in any App Shortcut or as a Negative Phrase".to_string())),
                Some((_, aid)) => {
                    let typed = shortcut_parameters(data, aid)?;
                    let value = st(&l["stringUnit"], "value");
                    if !value.contains("${applicationName}") {
                        problems.push(("error", "Every App Shortcut utterance should contain '${applicationName}'".into()));
                    }
                    for c in slot.captures_iter(value).filter(|c| &c[1] != "applicationName") {
                        if !data["actions"][aid]["parameters"].as_array().into_iter().flatten().any(|p| st(p, "name") == &c[1]) {
                            problems.push(("error", format!("Parameter named {} not found in {aid}", &c[1])));
                        } else if !typed.iter().any(|p| p.0 == c[1]) {
                            problems.push(("error", format!("'AppEntity' and 'AppEnum' are the only allowed types for '{}'", &c[1])));
                        }
                    }
                }
            }
            for (status, message) in problems {
                ok &= status != "error";
                out.extend(lines.iter().map(|line| json!({"key": key, "languageCode": lang, "line": line, "message": message, "path": catalog, "status": status})));
            }
        }
    }
    if ok {
        out.push(json!({"message": "", "path": catalog, "status": "success"}));
    }
    let mut s = String::new();
    apple_pretty(&Value::Array(out), 0, &mut s);
    Ok((ok, (s + "\n").into_bytes()))
}

/// Writes OUTPUT/Metadata.appintents for the module and trains its App Shortcuts (nothing when the binary does not
/// load AppIntents or the module declares nothing App Intents reads); the lines to print
pub fn run(o: &Opts) -> Result<Vec<String>> {
    let data = match extract(o)? {
        Extraction::Skipped => {
            eprintln!("{SKIPPED}");
            return Ok(vec![]);
        }
        Extraction::Empty => {
            eprintln!("{EMPTY}");
            return Ok(vec![]);
        }
        Extraction::Found(d, _) => d,
    };
    let root = o.output.join("Metadata.appintents");
    write_metadata(&root, &data, &o.xcode_version)?;
    let c = |k: &str| count(&data, k);
    let mut lines = vec![format!("{}: {} intents, {} entities, {} queries, {} enums, {} App Shortcuts", root.display(), c("actions"), c("entities"), c("queries"), c("enums"), c("autoShortcuts"))];
    // Xcode trains App Shortcuts for iOS targets only
    if o.platform_family == "iOS" {
        let info = o.info_plist.clone().unwrap_or_else(|| o.output.join("Info.plist"));
        let t = Training { product: &o.output, metadata: &root, temp_dir: None, bundle_id: &o.bundle_identifier, info_plist: &info, ssu_resources: o.ssu_resources.as_deref(), timestamp: o.timestamp };
        for (l, _, v) in train(&t, &data)?.map(|r| r.archives).unwrap_or_default() {
            lines.push(format!("{}: App Shortcuts trained for {l}", v.display()));
        }
    }
    Ok(lines)
}

/// What appintentsnltrainingprocessor reads
pub struct Training<'a> {
    /// the bundle (its .lproj dirs are the locales trained besides the development region)
    pub product: &'a Path,
    /// its Metadata.appintents (extract.actionsdata in, root.ssu.yaml out)
    pub metadata: &'a Path,
    /// Xcode's $(TARGET_TEMP_DIR)/ssu: a copy of root.ssu.yaml
    pub temp_dir: Option<&'a Path>,
    pub bundle_id: &'a str,
    pub info_plist: &'a Path,
    /// Xcode's SiriSSUKitModel resources
    pub ssu_resources: Option<&'a Path>,
    /// the NLU archives' timestamp (default: SOURCE_DATE_EPOCH, else now)
    pub timestamp: Option<i64>,
}

/// What training wrote: Xcode's log lines, and each locale's archive (locale, nlu dir, its .version file)
pub struct Trained {
    pub log: Vec<String>,
    pub archives: Vec<(String, PathBuf, PathBuf)>,
}

/// appintentsnltrainingprocessor: root.ssu.yaml for every locale of the bundle (its .lproj dirs and its development
/// region) and one NLU archive per locale: <locale>.lproj/nlu.appintents, or Metadata.appintents/nlu for a development
/// region with no .lproj. Phrases come from each locale's AppShortcuts.strings, enum and entity names from its
/// Localizable.strings, the app's name from its InfoPlist.strings. None without App Shortcuts
pub fn train(t: &Training, data: &Value) -> Result<Option<Trained>> {
    if data["autoShortcuts"].as_array().is_none_or(|a| a.is_empty()) {
        return Ok(None);
    }
    let info = super::dict(t.info_plist)?;
    let s = |k: &str| info.get(k).and_then(plist::Value::as_string).filter(|v| !v.is_empty());
    let app_name = s("CFBundleDisplayName").or(s("CFBundleName")).with_context(|| format!("{}: no CFBundleDisplayName or CFBundleName (Unable to parse Info.plist)", t.info_plist.display()))?;
    let res = t.ssu_resources.context("App Shortcuts need Xcode's SiriSSUKitModel resources (x86sim dev setup sdk --xip, or x86sim ctl xip siri-ssu <Xcode.xip>)")?;
    let mut names: Vec<String> = super::glob_dir(t.product, "", ".lproj").iter().filter(|p| p.is_dir()).map(|p| p.file_stem().unwrap().to_string_lossy().into_owned()).collect();
    names.extend(info.get("CFBundleDevelopmentRegion").and_then(plist::Value::as_string).map(String::from));
    names.sort();
    names.dedup();
    let lproj = |n: &str| Some(t.product.join(format!("{n}.lproj"))).filter(|d| d.is_dir());
    let locales = names.iter().map(|n| Locale::read(n, lproj(n).as_deref(), app_name, res)).collect::<Result<Vec<_>>>()?;
    let (model, mut log) = ssu_model(data, t.bundle_id, &locales)?.context("no model")?;
    let yaml = yaml_dump(&model);
    if let Some(tmp) = t.temp_dir {
        write_file(&tmp.join("root.ssu.yaml"), yaml.as_bytes())?;
        log.push(format!("Generated AppIntents SSU YAML files in {}", crate::simctl::file_url(&tmp.to_string_lossy())));
    }
    write_file(&t.metadata.join("root.ssu.yaml"), yaml.as_bytes())?;
    log.push(format!("Copied AppIntents SSU YAML files to {}", crate::simctl::file_url(&t.metadata.to_string_lossy())));
    let ts = match t.timestamp {
        Some(ts) => ts,
        None => std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|s| s.parse().ok()).unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64),
    };
    let mut archives = vec![];
    for l in &locales {
        let one = locale_model(&model, &l.name);
        let hash = model_hash(&one);
        let dir = lproj(&l.name).map(|d| d.join("nlu.appintents")).unwrap_or_else(|| t.metadata.join("nlu"));
        // written anew: an earlier training's <md5>.version would stay beside this one
        let _ = std::fs::remove_dir_all(&dir);
        let version = dir.join(format!("{hash}.version"));
        write_file(&version, b"\0")?;
        write_file(&dir.join("nlu.lzfse"), &lzfse_compress(&nlu_archive(&one, res, ts, &hash)?)?)?;
        archives.push((l.name.clone(), dir, version));
    }
    Ok(Some(Trained { log, archives }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generics_and_yaml() {
        assert_eq!(split_generic("A.B<C, D<E, F>>"), ("A.B", vec!["C".to_string(), "D<E, F>".to_string()]));
        assert_eq!(split_generic("Swift.Int"), ("Swift.Int", vec![]));
        for (s, want) in [
            ("plain", "plain"),
            ("yes", "'yes'"),
            ("12", "'12'"),
            ("a: b", "'a: b'"),
            ("- x", "'- x'"),
            ("it's #1", "'it''s #1'"),
            ("it's", "it's"),
            ("x #y", "'x #y'"),
            ("", "''"),
            ("a\nb", "\"a\\nb\""),
            ("${+prefix}", "${+prefix}"),
            ("{${+prefix} }x", "'{${+prefix} }x'"),
        ] {
            assert_eq!(yaml_scalar(s), want, "{s}");
        }
        let vars = vec![("+p".to_string(), vec!["hey".to_string(), "ok".to_string()]), ("X".to_string(), vec!["a".to_string(), "b".to_string()])];
        assert_eq!(expand("{${+p} }open ${X}", &vars).unwrap(), vec!["open a", "open b", "hey open a", "hey open b", "ok open a", "ok open b"]);
        assert!(expand("${nope}", &vars).is_err());
        assert_eq!(expand("Öffne ${X} ö", &vars).unwrap(), vec!["Öffne a ö", "Öffne b ö"]);
        for (s, want) in [(r#""h\xE9 Siri""#, "hé Siri"), (r#""\u5582Siri""#, "喂Siri"), ("' it''s '", " it's "), ("  a  b ", "a  b")] {
            assert_eq!(yaml_value(s).unwrap(), want, "{s}");
        }
    }

    /// Which locales get a SiriSSUKitModel resource (Xcode 27.2's choices); the empty stringsdata as Xcode writes it
    #[test]
    fn locale_resources_and_stringsdata() {
        let res = std::env::temp_dir().join(format!("x86sim-ai-res-{}", std::process::id()));
        for n in ["en", "pt", "de", "zh_CN"] {
            write_file(&res.join(format!("prefix/{n}.yaml")), b"- Siri\n").unwrap();
        }
        for (l, want) in [("en", Some("en")), ("en-US", Some("en")), ("en_GB", Some("en")), ("en-GB", None), ("pt-BR", Some("pt")), ("pt-PT", None), ("de-DE", Some("de")), ("zh_CN", Some("zh_CN")), ("zh-Hans", None), ("zh-Hans-CN", None), ("fr", None)] {
            assert_eq!(resource_ref(&res, "prefix", l), want.map(|w| format!("ssu://Resources/prefix/{w}.yaml")), "{l}");
        }
        std::fs::remove_dir_all(&res).unwrap();
        let empty = "{\n  \"source\" : \"ExtractedAppShortcutsMetadata\",\n  \"tables\" : {\n\n  },\n  \"version\" : 2\n}";
        assert_eq!(String::from_utf8(stringsdata(None, None).unwrap()).unwrap(), empty);
    }

    /// System protocols (AudioPlaybackIntent -> AudioStarting, ...), supported modes and openAppWhenRun of intents that
    /// adopt AppIntents' system intent protocols, as Xcode 27.2's appintentsmetadataprocessor writes them (sysproto/
    /// actions.json, from its extract.actionsdata; the protocols' order changes from run to run there)
    #[test]
    fn system_protocols_as_xcode() {
        let d = crate::aot::repo_root().join("tests/dev/fixtures/appintentsmeta/sysproto");
        let want: Value = serde_json::from_slice(&std::fs::read(d.join("actions.json")).unwrap()).unwrap();
        let out = std::env::temp_dir().join(format!("x86sim-ai-sysproto-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let o = Opts {
            module_name: "Probe".into(),
            bundle_identifier: "org.example.Probe".into(),
            output: out.clone(),
            const_values: vec![d.join("Probe.swiftconstvalues")],
            xcode_version: "27A266a".into(),
            platform_family: "iOS".into(),
            ..Default::default()
        };
        run(&o).unwrap();
        let got: Value = serde_json::from_slice(&std::fs::read(out.join("Metadata.appintents/extract.actionsdata")).unwrap()).unwrap();
        std::fs::remove_dir_all(&out).unwrap();
        let sorted = |v: &Value| {
            let mut s: Vec<String> = v.as_array().unwrap().iter().map(|x| x.to_string()).collect();
            s.sort();
            s
        };
        let want = want.as_object().unwrap();
        assert_eq!(got["actions"].as_object().unwrap().len(), want.len());
        for (k, w) in want {
            let a = &got["actions"][k];
            assert_eq!(sorted(&a["systemProtocols"]), sorted(&w["systemProtocols"]), "{k}");
            assert_eq!(a["supportedModes"], w["supportedModes"], "{k}");
            assert_eq!(a["openAppWhenRun"], w["openAppWhenRun"], "{k}");
            let m = a["systemProtocolMetadata"].as_array().unwrap();
            assert_eq!(m.len(), 2 * w["systemProtocols"].as_array().unwrap().len(), "{k}");
            assert!(m.chunks(2).all(|p| p[0].is_string() && p[1] == json!({"empty": {}})), "{k}");
            assert_eq!(a["systemProtocolMetadataV2"], a["systemProtocolMetadata"], "{k}");
        }
    }

    /// A bundle with no locale at all (no .lproj, no CFBundleDevelopmentRegion): root.ssu.yaml with empty training
    /// corpuses (as Xcode 27.2 writes it) and no archive
    #[test]
    fn training_without_locales() {
        let Some(ssu) = std::env::var_os("SSU_RESOURCES").map(PathBuf::from).or_else(|| {
            let mut v = super::super::glob_dir(&crate::dev::home().join(".cache/xtool"), "darwin-", ".xtoolsdk.SiriSSUKitModel");
            v.pop()
        }) else {
            eprintln!("SKIP: no SiriSSUKitModel resources");
            return;
        };
        let min = crate::aot::repo_root().join("tests/dev/fixtures/appintentsmeta/min");
        let dir = std::env::temp_dir().join(format!("x86sim-ai-nolocale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (app, meta) = (dir.join("App.app"), dir.join("App.app/Metadata.appintents"));
        std::fs::create_dir_all(&meta).unwrap();
        let mut info = plist::Value::from_file(min.join("Info.plist")).unwrap();
        info.as_dictionary_mut().unwrap().remove("CFBundleDevelopmentRegion");
        info.to_file_xml(app.join("Info.plist")).unwrap();
        let data: Value = serde_json::from_slice(&std::fs::read(min.join("golden/Metadata.appintents/extract.actionsdata")).unwrap()).unwrap();
        let t = Training { product: &app, metadata: &meta, temp_dir: None, bundle_id: "org.example.IntentFixture", info_plist: &app.join("Info.plist"), ssu_resources: Some(&ssu), timestamp: Some(0) };
        let r = train(&t, &data).unwrap().unwrap();
        assert!(r.archives.is_empty());
        let yaml = std::fs::read_to_string(meta.join("root.ssu.yaml")).unwrap();
        assert!(yaml.contains("      corpuses:\n        training: []\n"), "{yaml}");
        assert!(!yaml.contains("locale:"), "{yaml}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The Shortcuts corpus app of aristidew1's orchard (bench/corpus/Shortcuts): its App Shortcuts' metadata, and each
    /// phrase in en and fr
    fn shortcuts_lab() -> (Value, Vec<(&'static str, &'static str)>) {
        let phrases = [
            ("StartFocusIntent", "Start Focus", ["Start a focus session in ${applicationName}", "Focus with ${applicationName}"], ["Démarrer une session de concentration dans ${applicationName}", "Me concentrer avec ${applicationName}"]),
            ("AddNoteIntent", "Add Note", ["Add a note in ${applicationName}", "New note in ${applicationName}"], ["Ajouter une note dans ${applicationName}", "Nouvelle note dans ${applicationName}"]),
            ("OpenSectionIntent", "Open Section", ["Open ${section} in ${applicationName}", "Show ${section} in ${applicationName}"], ["Ouvrir ${section} dans ${applicationName}", "Afficher ${section} dans ${applicationName}"]),
        ];
        let mut actions = Map::new();
        for (id, title, _, _) in &phrases {
            let params = match *id {
                "OpenSectionIntent" => json!([{"name": "section", "valueType": {"linkEnumeration": {"wrapper": {"identifier": "LabSection"}}}}]),
                "AddNoteIntent" => json!([{"name": "text", "valueType": {"primitive": {"wrapper": {"typeIdentifier": 0}}}}]),
                _ => json!([]),
            };
            actions.insert(id.to_string(), json!({"title": {"alternatives": [], "key": title}, "parameters": params}));
        }
        let cases: Vec<Value> = ["Inbox", "Today", "Archive"].iter().map(|t| json!({"displayRepresentation": {"title": {"alternatives": [], "key": t}}, "identifier": t.to_lowercase()})).collect();
        let data = json!({
            "actions": actions, "enums": [{"identifier": "LabSection", "cases": cases}], "entities": {},
            "autoShortcuts": phrases.iter().map(|(id, _, en, _)| json!({"actionIdentifier": id, "phraseTemplates": en.iter().map(|p| localized(p.to_string())).collect::<Vec<_>>()})).collect::<Vec<_>>(),
        });
        (data, phrases.iter().flat_map(|(_, _, en, fr)| en.iter().copied().zip(fr.iter().copied())).collect())
    }

    /// App Shortcuts in a bundle with localizations, as Xcode trains them: every language of the bundle (Base too),
    /// phrases from its AppShortcuts.strings (only the ones it translates) or else as written, its app name and enum
    /// case titles localized; a language without SiriSSUKitModel resources (Base, en-GB) has no prefix and no negatives.
    /// The MD5s are Xcode's (each language's nlu.appintents/<md5>.version, root.ssu.yaml in one of its locale orders):
    /// Xcode 26.6 for the corpus app as built (orchard's reference runs 47726625742 and 47728102508), Xcode 27.3 for
    /// it and its variants (its appintentsnltrainingprocessor run on the built app, 2026-12-17). Stand-in phrase
    /// resources: the model names them, the archive's contents are not compared here
    #[test]
    fn localized_training_as_xcode() {
        let d = std::env::temp_dir().join(format!("x86sim-ai-l10n-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (app, res) = (d.join("Shortcuts.app"), d.join("ssu"));
        for (kind, l) in [("prefix", "en"), ("prefix", "fr"), ("standardAppShortcutNegatives", "en"), ("standardAppShortcutNegatives", "fr")] {
            write_file(&res.join(kind).join(format!("{l}.yaml")), b"- word\n").unwrap();
        }
        let strings = |p: &str, kv: &[(&str, &str)]| {
            let d: plist::Dictionary = kv.iter().map(|(k, v)| (k.to_string(), plist::Value::from(*v))).collect();
            std::fs::create_dir_all(app.join(p).parent().unwrap()).unwrap();
            plist::to_file_binary(app.join(p), &d).unwrap();
        };
        strings("Info.plist", &[("CFBundleDisplayName", "Shortcuts Lab"), ("CFBundleDevelopmentRegion", "en")]);
        strings("en.lproj/InfoPlist.strings", &[("CFBundleDisplayName", "Shortcuts Lab")]);
        strings("fr.lproj/InfoPlist.strings", &[("CFBundleDisplayName", "Labo Raccourcis")]);
        strings("en.lproj/Localizable.strings", &[("Inbox", "Inbox"), ("Today", "Today"), ("Archive", "Archive")]);
        strings("fr.lproj/Localizable.strings", &[("Inbox", "Boîte de réception"), ("Today", "Aujourd’hui"), ("Archive", "Archives"), ("Start Focus", "Démarrer la concentration")]);
        let (data, fr) = shortcuts_lab();
        let (meta, temp) = (app.join("Metadata.appintents"), d.join("temp"));
        let t = Training { product: &app, metadata: &meta, temp_dir: Some(&temp), bundle_id: "dev.orchard.bench.Shortcuts", info_plist: &app.join("Info.plist"), ssu_resources: Some(&res), timestamp: Some(1796605757) };
        let md5 = |p: &Path| format!("{:x}", <md5::Md5 as md5::Digest>::digest(std::fs::read(p).unwrap()));
        let version = |l: &str| super::super::files(&app.join(format!("{l}.lproj/nlu.appintents"))).iter().filter_map(|p| p.file_name()?.to_str()?.strip_suffix(".version").map(String::from)).collect::<Vec<_>>();
        // the phrases as written (no AppShortcuts.strings): both languages still trained
        let out = train(&t, &data).unwrap().unwrap();
        assert_eq!(version("en"), ["e45803aaef931ea4e52eb466f77c929c"]);
        assert_eq!(version("fr"), ["fd3a755397784a5db3150d210afda48c"]);
        assert_eq!(md5(&meta.join("root.ssu.yaml")), "194caaea17d18bf4523bf099b59d91a9");
        assert_eq!(out.log[1], "Training 'Start a focus session in ${+applicationName}|Focus with ${+applicationName}' for fr");
        // localized phrases (a training again: the earlier archives replaced)
        strings("en.lproj/AppShortcuts.strings", &fr.iter().map(|(en, _)| (*en, *en)).collect::<Vec<_>>());
        strings("fr.lproj/AppShortcuts.strings", &fr);
        let out = train(&t, &data).unwrap().unwrap();
        assert_eq!(version("en"), ["e45803aaef931ea4e52eb466f77c929c"]);
        assert_eq!(version("fr"), ["d1fbeaa91e521a182a31019d81172405"]);
        assert_eq!(md5(&meta.join("root.ssu.yaml")), "451a44d16154a9d35c62d0ce9d3983d0");
        assert_eq!(md5(&temp.join("root.ssu.yaml")), "451a44d16154a9d35c62d0ce9d3983d0");
        assert_eq!(out.log[5], "Training 'Ouvrir ${LabSection} dans ${+applicationName}|Afficher ${LabSection} dans ${+applicationName}' for fr");
        assert_eq!(out.log[6..10], ["Training Negative Phrases '' for en", "Training Negative Phrases '' for fr", "Application name 'Shortcuts Lab' for en", "Application name 'Labo Raccourcis' for fr"]);
        // Xcode 27.3's variants: a Base localization (trained, phrases as written)
        std::fs::create_dir_all(app.join("Base.lproj")).unwrap();
        train(&t, &data).unwrap().unwrap();
        assert_eq!(version("Base"), ["b48090d604c73012821813e779d8c623"]);
        std::fs::remove_dir_all(app.join("Base.lproj")).unwrap();
        // a regional variant with no resources of its own
        strings("en-GB.lproj/InfoPlist.strings", &[("CFBundleDisplayName", "Shortcuts Lab")]);
        train(&t, &data).unwrap().unwrap();
        assert_eq!(version("en-GB"), ["cb2275d5b7884d883b8ce8b5c38b3b1f"]);
        std::fs::remove_dir_all(app.join("en-GB.lproj")).unwrap();
        // fr translating one phrase of a shortcut less: that shortcut trains the other one only
        strings("fr.lproj/AppShortcuts.strings", &fr.iter().filter(|p| p.0 != "Focus with ${applicationName}").copied().collect::<Vec<_>>());
        let out = train(&t, &data).unwrap().unwrap();
        assert_eq!(version("fr"), ["af99c34156941d7b92040e160760b54a"]);
        assert_eq!(out.log[1], "Training 'Démarrer une session de concentration dans ${+applicationName}' for fr");
        // the development region without its .lproj: trained into Metadata.appintents/nlu
        std::fs::remove_dir_all(app.join("en.lproj")).unwrap();
        let out = train(&t, &data).unwrap().unwrap();
        assert!(meta.join("nlu/e45803aaef931ea4e52eb466f77c929c.version").is_file());
        assert_eq!(out.archives.len(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// The App Shortcuts string catalog check, as Xcode 27.3's appshortcutstringsprocessor reports it for the corpus
    /// app's AppShortcuts.xcstrings and its variants (2026-12-17; the catalogs written as here, so the lines are its)
    #[test]
    fn shortcut_strings_as_xcode() {
        let (data, phrases) = shortcuts_lab();
        let d = std::env::temp_dir().join(format!("x86sim-ai-strings-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let unit = |v: &str| json!({"stringUnit": {"state": "translated", "value": v}});
        let check = |edit: &dyn Fn(&mut Value)| {
            let mut strings = Map::new();
            for (en, fr) in &phrases {
                strings.insert(en.to_string(), json!({"extractionState": "manual", "localizations": {"en": unit(en), "fr": unit(fr)}}));
            }
            let mut cat = json!({"sourceLanguage": "en", "strings": strings, "version": "1.0"});
            edit(&mut cat);
            let p = d.join("AppShortcuts.xcstrings");
            std::fs::write(&p, serde_json::to_string_pretty(&cat).unwrap()).unwrap();
            let (ok, out) = check_shortcut_strings(&data, &p).unwrap();
            let v: Vec<Value> = serde_json::from_slice(&out).unwrap();
            (ok, v.iter().map(|e| format!("{} {} {} {}: {}", st(e, "status"), st(e, "languageCode"), e["line"], st(e, "key"), st(e, "message"))).collect::<Vec<_>>())
        };
        let set = |key: &'static str, lang: &'static str, v: &'static str| move |c: &mut Value| c["strings"][key]["localizations"][lang] = unit(v);
        assert_eq!(check(&|_| {}), (true, vec!["success  null : ".to_string()]));
        let app_name = "Every App Shortcut utterance should contain '${applicationName}'";
        assert_eq!(check(&set("Focus with ${applicationName}", "fr", "Me concentrer")), (false, [21, 27].map(|l| format!("error fr {l} Focus with ${{applicationName}}: {app_name}")).to_vec()));
        let typed = "'AppEntity' and 'AppEnum' are the only allowed types for 'text'";
        assert_eq!(check(&set("Add a note in ${applicationName}", "fr", "Ajouter ${text} dans ${applicationName}")), (false, [4, 10].map(|l| format!("error fr {l} Add a note in ${{applicationName}}: {typed}")).to_vec()));
        let missing = "Parameter named foo not found in OpenSectionIntent";
        assert_eq!(check(&set("Open ${section} in ${applicationName}", "fr", "Ouvrir ${foo} dans ${applicationName}")), (false, [55, 61].map(|l| format!("error fr {l} Open ${{section}} in ${{applicationName}}: {missing}")).to_vec()));
        // the source language is not checked
        assert!(check(&set("Open ${section} in ${applicationName}", "en", "Open ${section} now")).0);
        let unused = |c: &mut Value| c["strings"]["Unused phrase"] = json!({"localizations": {"fr": unit("Rien")}});
        assert_eq!(check(&unused), (true, vec!["warning fr 106 Unused phrase: This phrase is not used in any App Shortcut or as a Negative Phrase".to_string(), "success  null : ".into()]));
        // Xcode's form: Foundation's pretty JSON, sorted keys, escaped slashes
        check(&|_| {});
        let p = d.join("AppShortcuts.xcstrings");
        let (_, out) = check_shortcut_strings(&data, &p).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), format!("[\n  {{\n    \"message\" : \"\",\n    \"path\" : \"{}\",\n    \"status\" : \"success\"\n  }}\n]\n", p.display().to_string().replace('/', "\\/")));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// The fork's tests/appintentsmeta goldens: Xcode 27.0's Metadata.appintents, byte for byte (SSU_RESOURCES:
    /// Xcode's SiriSSUKitModel resources; skipped without them)
    #[test]
    fn xcode_goldens() {
        let fixtures = crate::aot::repo_root().join("tests/dev/fixtures/appintentsmeta");
        let Some(ssu) = std::env::var_os("SSU_RESOURCES").map(PathBuf::from).or_else(|| {
            let mut v = super::super::glob_dir(&crate::dev::home().join(".cache/xtool"), "darwin-", ".xtoolsdk.SiriSSUKitModel");
            v.pop()
        }) else {
            eprintln!("SKIP: no SiriSSUKitModel resources");
            return;
        };
        for case in ["min", "nnw", "probeD"] {
            let d = fixtures.join(case);
            let args: Vec<String> = std::fs::read_to_string(d.join("args")).unwrap().split_whitespace().map(str::to_string).collect();
            let out = std::env::temp_dir().join(format!("x86sim-ai-{case}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&out);
            let o = Opts {
                module_name: args[1].clone(),
                bundle_identifier: args[3].clone(),
                timestamp: Some(args[5].parse().unwrap()),
                output: out.clone(),
                info_plist: Some(d.join("Info.plist")),
                ssu_resources: Some(ssu.clone()),
                const_values: super::super::glob_dir(&d, "", ".swiftconstvalues"),
                xcode_version: "27A266a".into(),
                platform_family: "iOS".into(),
                ..Default::default()
            };
            run(&o).unwrap();
            let golden = d.join("golden");
            for f in super::super::files(&golden) {
                let rel = f.strip_prefix(&golden).unwrap();
                assert_eq!(std::fs::read(out.join(rel)).unwrap(), std::fs::read(&f).unwrap(), "{case}: {}", rel.display());
            }
            assert_eq!(super::super::files(&out).len(), super::super::files(&golden).len(), "{case}");
            std::fs::remove_dir_all(&out).unwrap();
        }
    }
}
