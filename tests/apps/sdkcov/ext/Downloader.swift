// sdkcov Background Assets downloader extension (iOS, tvOS, visionOS: <app>/Extensions/sdkcovDownloader.appex,
// com.apple.background-asset-downloader-extension): AssetPackManager traps in an app with BAAppGroupID that has none
// ("The app lacks a Background Assets downloader extension", Apple's simulator too). Apple-hosted (managed) asset packs:
// the protocol's defaults do the work; it only marks its launches (Marks.swift).
// (P30) The BADownloaderExtension callbacks ManagedDownloaderExtension refines: a background BAURLDownload the app
// scheduled (checks/P30_Gaps.swift, from its loopback TLS server) ends here. The loopback server's test certificate is
// accepted, the finished file's bytes are marked; every callback leaves a mark. (These replace the managed defaults:
// Apple-hosted asset packs never download in the simulator: AssetPackManager answers each call with an error.)
import Foundation
import BackgroundAssets
import ExtensionFoundation

@main
struct SDKCovDownloader: ManagedDownloaderExtension {
    init() { sdkcovMark("downloader-launch", "pid \(ProcessInfo.processInfo.processIdentifier)") }
    func shouldDownload(_ assetPack: AssetPack) -> Bool {
        sdkcovMark("downloader-should", assetPack.id)
        return true
    }
    func downloads(for request: BAContentRequest, manifestURL: URL, extensionInfo: BAAppExtensionInfo) -> Set<BADownload> {
        sdkcovMark("downloader-request", "\(request.rawValue)")
        return []
    }
    func backgroundDownload(_ download: BADownload, didReceive challenge: URLAuthenticationChallenge) async -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        let space = challenge.protectionSpace
        sdkcovMark("downloader-challenge", "\(download.identifier) \(space.authenticationMethod.replacingOccurrences(of: "NSURLAuthenticationMethod", with: "")) \(space.host)")
        if space.host == "127.0.0.1", let t = space.serverTrust { return (.useCredential, URLCredential(trust: t)) }
        return (.performDefaultHandling, nil)
    }
    func backgroundDownload(_ failedDownload: BADownload, failedWithError error: Error) {
        let e = error as NSError
        sdkcovMark("downloader-failed", "\(failedDownload.identifier) \(e.domain) \(e.code)")
    }
    func backgroundDownload(_ finishedDownload: BADownload, finishedWithFileURL fileURL: URL) {
        let n = (try? Data(contentsOf: fileURL))?.count ?? -1
        sdkcovMark("downloader-finished", "\(finishedDownload.identifier) \(n)")
    }
}
