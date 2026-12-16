// Linux stand-in for Apple's actool: every call Swift Build makes for Xcode projects (through `x86sim tool actool`,
// which writes the asset symbols itself) and for Swift packages under xtool, ship.sh's app icon. Catalogs compile to
// Assets.car through AssetKit; the partial Info.plist, loose icon files and answers are Xcode 27.2's actool's
// (tests/dev/actool_e2e.py holds Apple's results).
import AssetKit
import DarwinAssets
import Foundation

let actoolVersion = (bundle: "25408", short: "27.2")

func fail(_ message: String) -> Never {
    print("/* com.apple.actool.errors */\n: error: \(message)\n")
    exit(1)
}

// MARK: - Host programs

/// AssetKit runs a host program for SVG, PDF and HEIC images. A catalog with one of them fails here when the program is
/// missing, naming its package (the table in core hosttools.rs; its test checks these lines), not deep inside AssetKit.
/// Returns the HEIC decoder: libheif's heif-dec, or heif-convert as older libheif names it.
func hostPrograms(in catalog: URL) -> String {
    let path = (ProcessInfo.processInfo.environment["PATH"] ?? "").split(separator: ":")
    func find(_ names: [String]) -> String? {
        names.lazy.flatMap { n in path.lazy.map { "\($0)/\(n)" } }.first { FileManager.default.isExecutableFile(atPath: $0) }
    }
    var exts = Set<String>()
    let files = FileManager.default.enumerator(at: catalog, includingPropertiesForKeys: nil)
    while let f = files?.nextObject() as? URL { exts.insert(f.pathExtension.lowercased()) }
    let programs: [(exts: Set<String>, names: [String], what: String, packages: String)] = [
        (["svg"], ["rsvg-convert"], "SVG", "apt librsvg2-bin, dnf librsvg2-tools, pacman librsvg"),
        (["pdf"], ["pdftocairo"], "PDF", "apt poppler-utils, dnf poppler-utils, pacman poppler"),
        (["heic", "heif"], ["heif-dec", "heif-convert"], "HEIC", "apt libheif-examples, dnf libheif-tools, pacman libheif"),
    ]
    for p in programs where !p.exts.isDisjoint(with: exts) && find(p.names) == nil {
        fail("missing \(p.names.joined(separator: " or ")) (package \(p.packages)), needed for asset catalogs with \(p.what) images: install it from the hub's Setup → This computer, or with `x86sim aot setup install-missing`")
    }
    return find(["heif-dec", "heif-convert"]) ?? "/usr/bin/env"
}

// MARK: - Arguments

var catalogs: [String] = []
var options: [String: [String]] = [:]
// Every option Swift Build's AssetCatalogCompiler.xcspec (and xtool / ship.sh) passes; anything else is refused, so
// a new Xcode option shows up as an error rather than as a misread catalog path.
let valueFlags: Set<String> = [
    "--compile", "--output-format", "--export-dependency-info", "--output-partial-info-plist",
    "--minimum-deployment-target", "--platform", "--app-icon", "--accent-color", "--bundle-identifier",
    "--generate-swift-asset-symbols", "--generate-objc-asset-symbols", "--generate-asset-symbol-index",
    "--generate-swift-asset-symbol-extensions", "--generate-asset-symbol-framework-support",
    "--generate-asset-symbol-backwards-deployment-support", "--enable-on-demand-resources", "--development-region",
    "--target-device", "--alternate-app-icon", "--launch-image", "--widget-background-color",
    "--include-language", "--sticker-pack-strings-file", "--standalone-icon-behavior", "--ui-framework-family",
    "--lightweight-asset-runtime-mode", "--flattened-app-icon-path", "--filter-for-device-model",
    "--filter-for-device-os-version", "--filter-for-thinning-device-configuration", "--asset-pack-output-specifications",
    "--leaderboard-identifier-prefix", "--leaderboard-set-identifier-prefix", "--complication",
    "--stickers-icon-role", "--sticker-pack-identifier-prefix", "--optimization", "--enable-incremental-distill",
    "--target-name", "--include-partial-info-plist-localizations", "--enable-icon-stack-fallback-generation",
]
let boolFlags: Set<String> = [
    "--version", "--notices", "--warnings", "--errors", "--compress-pngs", "--include-all-app-icons",
    "--skip-app-store-deployment", "--include-sticker-content", "--print-asset-tag-combinations",
]
var args = CommandLine.arguments.dropFirst().makeIterator()
while let arg = args.next() {
    // "--name=value" is "--name value" (--enable-icon-stack-fallback-generation=disabled)
    if arg.hasPrefix("--"), let eq = arg.firstIndex(of: "=") {
        let name = String(arg[..<eq])
        guard valueFlags.contains(name) else { fail("unknown option \(arg)") }
        options[name, default: []].append(String(arg[arg.index(after: eq)...]))
    } else if valueFlags.contains(arg) {
        guard let value = args.next() else { fail("missing value for \(arg)") }
        options[arg, default: []].append(value)
    } else if boolFlags.contains(arg) {
        options[arg, default: []].append("")
    } else if arg.hasPrefix("--") {
        fail("unknown option \(arg)")
    } else {
        catalogs.append(arg)
    }
}
@MainActor func option(_ name: String) -> String? { options[name]?.last }

/// A plist answer in --output-format (xml1, binary1) or actool's text form
@MainActor func answer(_ key: String, _ value: Any, text: String) throws {
    switch option("--output-format") {
    case "xml1", "binary1":
        let format: PropertyListSerialization.PropertyListFormat = option("--output-format") == "binary1" ? .binary : .xml
        FileHandle.standardOutput.write(try PropertyListSerialization.data(fromPropertyList: [key: value], format: format, options: 0))
    default:
        print("/* \(key) */\n\(text)", terminator: "")
    }
}

if options["--version"] != nil {
    let version = ["bundle-version": actoolVersion.bundle, "short-bundle-version": actoolVersion.short]
    try answer("com.apple.actool.version", version,
               text: "bundle-version: \(actoolVersion.bundle)\nshort-bundle-version: \(actoolVersion.short)\n")
    exit(0)
}

// Resolve symlinks: generated adapters link catalogs into the package, and Foundation on Linux lists a
// symlinked directory's children as non-directories, which silently emptied Mastodon's Preview Assets car.
let inputs = catalogs.map { URL(fileURLWithPath: $0).resolvingSymlinksInPath() }

// Swift Build asks which on-demand resource tag sets the catalogs use (asset packs are planned from them): each
// asset's distinct "on-demand-resource-tags", sorted, the sets ordered by size then name, as actool 27.2 answers.
if options["--print-asset-tag-combinations"] != nil {
    let combos = try TagCombinations.collect(inputs)
    try answer("com.apple.actool.asset-tag-combinations", combos,
               text: combos.flatMap { $0 }.map { $0 + "\n" }.joined())
    exit(0)
}

func report(_ outputs: [URL]) {
    print("/* com.apple.actool.compilation-results */")
    for url in outputs { print(url.path) }
    print("")
}

/// True when a colorset of that name survived the merge (the merge drops color-less placeholder entries, so this is
/// "the named color compiled"). The name has its namespaces: Element X's accent color is "colors/accent-color".
func hasColorSet(named name: String, in catalog: URL) -> Bool {
    func walk(_ dir: URL, _ prefix: String) -> Bool {
        let children = (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: [.isDirectoryKey])) ?? []
        for child in children where (try? child.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true {
            let base = child.deletingPathExtension().lastPathComponent
            if child.pathExtension == "colorset", prefix + base == name { return true }
            if !CatalogMerge.assetTypes.contains(child.pathExtension) {
                let json = (try? Data(contentsOf: child.appendingPathComponent("Contents.json")))
                    .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
                let namespace = (json?["properties"] as? [String: Any])?["provides-namespace"] as? Bool ?? false
                if walk(child, namespace ? prefix + child.lastPathComponent + "/" : prefix) { return true }
            }
        }
        return false
    }
    return walk(catalog, "")
}

// Every failure is reported as actool's error, not a crash
do {
    guard let outputDir = option("--compile").map({ URL(fileURLWithPath: $0) }) else { fail("--compile is required") }
    guard !catalogs.isEmpty else { fail("no .xcassets input") }
    try FileManager.default.createDirectory(at: outputDir, withIntermediateDirectories: true)

    // MARK: - Asset symbols

    let symbolFlags = ["--generate-swift-asset-symbols", "--generate-objc-asset-symbols", "--generate-asset-symbol-index"]
    if symbolFlags.contains(where: { options[$0] != nil }) {
        let assets = try inputs.flatMap { try AssetSymbols.collect(catalog: $0) }
        var written: [URL] = []
        if let path = option("--generate-asset-symbol-index") {
            try AssetSymbols.index(assets).write(to: URL(fileURLWithPath: path))
            written.append(URL(fileURLWithPath: path))
        }
        if let path = option("--generate-objc-asset-symbols") {
            try Data(AssetSymbols.objc(assets, bundleID: option("--bundle-identifier") ?? "").utf8)
                .write(to: URL(fileURLWithPath: path))
            written.append(URL(fileURLWithPath: path))
        }
        if let path = option("--generate-swift-asset-symbols") {
            try Data(AssetSymbols.swift(assets).utf8).write(to: URL(fileURLWithPath: path))
            written.append(URL(fileURLWithPath: path))
        }
        report(written.sorted { $0.path < $1.path })
        exit(0)
    }

    // MARK: - Compile

    // SwiftBuild passes every catalog of a target in one call; AssetKit compiles one catalog and
    // only some asset types. Everything left out is reported as a warning. Deselected app icon
    // sets drop silently, like Apple's actool (IceCubes oracle: 30 unselected appiconsets, empty
    // stdout).
    let appIcon = option("--app-icon")
    let alternateAppIcons = Set(options["--alternate-app-icon"] ?? [])
    let includeAllAppIcons = options["--include-all-app-icons"] != nil
    let standaloneLoose = option("--standalone-icon-behavior") != "none"
    let prepared = try CatalogMerge.prepare(
        inputs, appIcon: appIcon, alternateAppIcons: alternateAppIcons,
        includeAllAppIcons: includeAllAppIcons, platform: option("--platform") ?? "iphoneos",
        targetDevices: options["--target-device"] ?? ["iphone", "ipad"], launchImage: option("--launch-image"))
    let (source, singleSizeBundle) = try SingleSizeIcon.expandIfNeeded(
        catalog: prepared.catalog, appIcon: appIcon,
        idioms: options["--target-device"] ?? ["iphone", "ipad"])
    defer {
        for url in Set([prepared.catalog, source]) {
            try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
        }
    }
    if !prepared.skipped.isEmpty {
        print("/* com.apple.actool.document.warnings */")
        for item in prepared.skipped {
            let parts = item.split(separator: ":", maxSplits: 1)
            print("\(parts[0]): warning: skipped by the Linux actool:\(parts.count > 1 ? parts[1] : "")")
        }
        print("")
    }
    let idioms = options["--target-device"] ?? ["iphone", "ipad"]
    var iconComposer = prepared.iconComposer
    iconComposer?.idioms = idioms
    // Alternates get the target devices themselves: with an appiconset primary (or
    // no primary .icon) there is no .icon input to inherit them from, and empty
    // idioms silently drop the pre-rendered Icon Image and MultiSized renditions.
    let alternateIconComposers = prepared.alternateIconComposers.map { input -> IconComposerCompiler.Input in
        var input = input
        input.idioms = idioms
        return input
    }
    // --platform selects the car schema: macosx gets macOS 26's 13-attribute
    // rendition-key layout (FINDINGS 60); every other value keeps the iOS bytes.
    let result = try await XCAssetCompiler(
            deploymentTarget: option("--minimum-deployment-target") ?? "17.0",
            platform: option("--platform") ?? "iphoneos",
            heicDecoder: HeifConvertDecoder(executablePath: hostPrograms(in: source)))
        .compile(catalog: source, appIconName: appIcon, iconComposer: iconComposer,
                 alternateIconComposers: alternateIconComposers)
    var outputs: [URL] = []
    if result.renditionCount > 0 {
        // actool 27.0 writes no Assets.car when no rendition survives; an empty car stalls App Store processing.
        let car = outputDir.appendingPathComponent("Assets.car")
        try result.carData.write(to: car)
        outputs.append(car)
    }

    var partial: [String: Any] = [:]
    let platform = option("--platform") ?? "iphoneos"
    // an Icon Composer primary wins over a same-named app icon set (Home Assistant's AppIcon.dev)
    if let icon = iconComposer != nil ? result.appIconBundle : singleSizeBundle ?? result.appIconBundle,
       appIcon == icon.primaryIconName {
        var additions = icon.infoPlistAdditions
        var loose = standaloneLoose ? icon.looseFiles : []
        let name = icon.primaryIconName
        if platform.hasPrefix("iphone") || platform.hasPrefix("watch") {
            // actool 27.2's iOS shape (DeTeXt, Moonlight, xDrip's extension, WordPress's, isowords' App Clip):
            // --standalone-icon-behavior none names no files and writes none; "all" with a set of sized slots writes
            // every slot (iPad ones "~ipad") and names their sizes, iPad's with 60 pt; otherwise the iPhone 60 pt
            // and iPad 76 pt files. watchOS names none and writes none (Pomosh's watch app).
            let ios = platform.hasPrefix("iphone"), ipad = idioms.contains("ipad")
            let everySlot = option("--standalone-icon-behavior") == "all" && singleSizeBundle == nil
                && iconComposer == nil && result.appIconBundle != nil
            func size(_ file: LooseFile) -> String {
                String(file.name.dropFirst(name.count).dropLast(4).prefix { $0 != "@" && $0 != "~" }.prefix { $0 != "x" })
            }
            let sizes = { (files: [LooseFile]) in
                Set(files.map(size)).sorted { Double($0) ?? 0 < Double($1) ?? 0 }.map { "\(name)\($0)x\($0)" } }
            if everySlot {
                loose = loose.filter { ipad || !$0.name.hasSuffix("~ipad.png") }
            } else {
                loose = loose.compactMap { file -> LooseFile? in
                    switch file.name {
                    case "\(name)60x60@2x.png": file
                    case "\(name)76x76@2x~ipad.png", "\(name)76x76@2x.png": ipad ? LooseFile(name: "\(name)76x76@2x~ipad.png", data: file.data) : nil
                    default: nil
                    }
                }
            }
            let phoneFiles = everySlot ? sizes(loose.filter { !$0.name.hasSuffix("~ipad.png") }) : ["\(name)60x60"]
            let padFiles = everySlot ? sizes(loose.filter { $0.name.hasSuffix("~ipad.png") } + [LooseFile(name: "\(name)60x60.png", data: Data())])
                : ["\(name)60x60", "\(name)76x76"]
            func primary(_ files: [String]) -> [String: any Sendable] {
                var dict: [String: any Sendable] = ["CFBundleIconName": name]
                if ios, standaloneLoose { dict["CFBundleIconFiles"] = files }
                return ["CFBundlePrimaryIcon": dict]
            }
            additions = ["CFBundleIcons": primary(phoneFiles)]
            if ios, ipad { additions["CFBundleIcons~ipad"] = primary(padFiles) }
            if !ios || !standaloneLoose { loose = [] }
        }
        // CFBundleAlternateIcons: Apple lists every compiled alternate icon with
        // just its CFBundleIconName (IceCubes oracle partial.plist), inside both
        // CFBundleIcons and CFBundleIcons~ipad.
        if !icon.alternateIconNames.isEmpty {
            let alternates = Dictionary(uniqueKeysWithValues: icon.alternateIconNames.map {
                ($0, ["CFBundleIconName": $0] as [String: any Sendable])
            })
            for key in ["CFBundleIcons", "CFBundleIcons~ipad"] {
                if var dict = additions[key] as? [String: any Sendable] {
                    dict["CFBundleAlternateIcons"] = alternates
                    additions[key] = dict
                }
            }
        }
        partial.merge(additions) { $1 }
        for file in loose {
            let url = outputDir.appendingPathComponent(file.name)
            try file.data.write(to: url)
            outputs.append(url)
        }
    }
    if !prepared.launchImages.isEmpty {
        partial["UILaunchImages"] = prepared.launchImages
    }
    // The accent and widget-background names are only recorded when a color of
    // that name actually compiled into the car (an empty placeholder colorset
    // compiles to nothing and no key is written — IceCubes app oracle: empty
    // AccentColor.colorset + --accent-color -> no NSAccentColorName; widget
    // oracle: defined colors -> both keys).
    for (flag, key) in [("--accent-color", "NSAccentColorName"),
                        ("--widget-background-color", "NSWidgetBackgroundColorName")] {
        if let name = option(flag), hasColorSet(named: name, in: source) {
            partial[key] = name
        }
    }
    if let path = option("--output-partial-info-plist") {
        let url = URL(fileURLWithPath: path)
        try PropertyListSerialization.data(fromPropertyList: partial, format: .xml, options: 0).write(to: url)
        outputs.append(url)
    }
    if let path = option("--export-dependency-info") {
        // ld64-style dependency info: 0x00 tool version, 0x10 input, 0x40 output; NUL-terminated strings.
        var deps = Data([0x00]) + Data("actool-\(actoolVersion.bundle)".utf8) + Data([0])
        for input in inputs { deps += Data([0x10]) + Data(input.path.utf8) + Data([0]) }
        for url in outputs { deps += Data([0x40]) + Data(url.path.utf8) + Data([0]) }
        try deps.write(to: URL(fileURLWithPath: path))
    }
    report(outputs)
} catch {
    fail("\(error)")
}
