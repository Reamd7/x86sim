//! `x86sim repos`: work across x86Sim's submodules (the ones we change are forks in the x86sim GitHub org; the rest
//! come straight from their upstreams and are skipped by upstream-sync). docs/REPOS.md.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const HELP: &str = "\
usage: x86sim repos [status]         dirty / unpushed submodules, with their branch
       x86sim repos commit -m MSG [--dry-run]
                                     commit tracked changes in every dirty submodule (deepest first) with MSG, push
                                     each to its branch, then commit and push the bumped pointers in x86sim
       x86sim repos upstream-sync [--apply] [PATH...]
                                     for each fork with an x86sim branch: fetch the GitHub parent's default branch
                                     and rebase x86sim onto it (dry run: report behind/ahead and conflicts only).
                                     --apply rebases clean trees and pushes with --force-with-lease; a conflicting
                                     rebase is aborted and reported. Forks without an x86sim branch get GitHub's
                                     \"Sync fork\" (merge-upstream) on their default branch.
                                     A top-level submodule may name another branch (.gitmodules branch = main) and
                                     sync = merge: upstream is then merged into that branch (a fork whose history
                                     already has merges, e.g. external/metal2vulkan) and pushed without force.
Untracked files are never added; they are listed so they can be added (or ignored) by hand.";

/// The checkout; every path is relative to it
struct Repo(PathBuf);

/// stdout of a command that succeeded, trailing newlines off
fn out(mut c: Command) -> Option<String> {
    let o = c.stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim_end().to_string())
}

/// whether it succeeded, its output dropped
fn quiet(mut c: Command) -> bool {
    c.stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// whether it succeeded, its output shown
fn run(mut c: Command) -> bool {
    c.status().is_ok_and(|s| s.success())
}

fn gh(args: &[&str]) -> Option<String> {
    let mut c = Command::new("gh");
    c.args(args).stdin(Stdio::null());
    out(c).filter(|s| !s.is_empty())
}

fn lines(s: Option<String>) -> Vec<String> {
    s.unwrap_or_default().lines().filter(|l| !l.is_empty()).map(String::from).collect()
}

impl Repo {
    /// git in submodule `p` ("." for x86sim)
    fn git<const N: usize>(&self, p: &str, args: [&str; N]) -> Command {
        let mut c = Command::new("git");
        c.current_dir(&self.0).stdin(Stdio::null()).args(["-C", p]).args(args);
        c
    }

    /// submodule paths, deepest first (reverse of foreach's pre-order: children come after their parents)
    fn subs(&self) -> Vec<String> {
        let mut s = lines(out(self.git(".", ["submodule", "foreach", "--recursive", "-q", "echo \"$displaypath\""])));
        s.reverse();
        s
    }

    /// a top-level submodule's .gitmodules setting (KEY: branch, sync); nested submodules have none
    fn modcfg(&self, p: &str, key: &str) -> Option<String> {
        let paths = lines(out(self.git(".", ["config", "-f", ".gitmodules", "--get-regexp", r"^submodule\..*\.path$"])));
        let name = paths.iter().find_map(|l| l.split_once(' ').filter(|(_, v)| *v == p)?.0.strip_prefix("submodule.")?.strip_suffix(".path").map(String::from))?;
        out(self.git(".", ["config", "-f", ".gitmodules", &format!("submodule.{name}.{key}")])).filter(|s| !s.is_empty())
    }

    fn dirty(&self, p: &str) -> bool {
        out(self.git(p, ["status", "--porcelain", "--untracked-files=no"])).is_some_and(|s| !s.is_empty())
    }

    fn branch(&self, p: &str) -> Option<String> {
        out(self.git(p, ["symbolic-ref", "-q", "--short", "HEAD"]))
    }

    fn unpushed(&self, p: &str) -> bool {
        self.branch(p).is_some_and(|b| out(self.git(p, ["log", "--oneline", &format!("origin/{b}..{b}")])).is_some_and(|s| !s.is_empty()))
    }

    /// the first few untracked files, space-separated
    fn untracked(&self, p: &str) -> String {
        lines(out(self.git(p, ["ls-files", "--others", "--exclude-standard"]))).into_iter().take(5).collect::<Vec<_>>().join(" ")
    }

    fn last(&self, p: &str) -> String {
        out(self.git(p, ["log", "--oneline", "-1"])).unwrap_or_default()
    }

    /// the conflicting files of a failed merge or rebase in `p`, indented
    fn conflicts(&self, p: &str) {
        for f in lines(out(self.git(p, ["diff", "--name-only", "--diff-filter=U"]))) {
            println!("    {f}");
        }
    }

    fn status(&self) -> i32 {
        let mut n = 0;
        for p in self.subs() {
            let b = self.branch(&p).unwrap_or_else(|| format!("(detached {})", self.last_short(&p)));
            let (d, u) = (self.dirty(&p), self.unpushed(&p));
            if d || u {
                n += 1;
                println!("{p:<55} {b:<22} {}{}", if d { "changes " } else { "" }, if u { "unpushed" } else { "" });
            }
            let t = self.untracked(&p);
            if !t.is_empty() {
                println!("{p:<55} untracked: {t}");
            }
        }
        if n == 0 {
            println!("all submodules clean and pushed");
        }
        for l in lines(out(self.git(".", ["status", "--short", "--ignore-submodules=all", "--untracked-files=no"]))) {
            println!("x86sim: {l}");
        }
        0
    }

    fn last_short(&self, p: &str) -> String {
        out(self.git(p, ["rev-parse", "--short", "HEAD"])).unwrap_or_default()
    }

    fn commit(&self, args: &[String]) -> i32 {
        let (mut msg, mut dry) = (String::new(), false);
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "-m" => msg = it.next().cloned().unwrap_or_default(),
                "--dry-run" | "-n" => dry = true,
                _ => {
                    eprintln!("repos commit: unknown argument {a}");
                    return 2;
                }
            }
        }
        if msg.is_empty() {
            eprintln!("repos commit: -m MSG is required");
            return 2;
        }
        for p in self.subs() {
            let d = self.dirty(&p);
            if !d && !self.unpushed(&p) {
                continue;
            }
            let Some(b) = self.branch(&p) else {
                eprintln!("{p}: has changes but is on a detached HEAD; check out its x86sim branch first");
                return 1;
            };
            let t = self.untracked(&p);
            if !t.is_empty() {
                println!("{p}: not adding untracked: {t}");
            }
            if dry {
                println!("would commit+push {p} ({b})");
                continue;
            }
            if d && !(run(self.git(&p, ["add", "-u"])) && run(self.git(&p, ["commit", "-q", "-m", &msg]))) {
                return 1;
            }
            if !run(self.git(&p, ["push", "-q", "origin", &b])) {
                eprintln!("{p}: push failed");
                return 1;
            }
            println!("{p}: {} -> origin/{b}", self.last(&p));
        }
        // x86sim: only the submodule pointers (other changes in the main repo are left alone)
        let bumped: Vec<String> = lines(out(self.git(".", ["diff", "--name-only", "--ignore-submodules=none"])))
            .into_iter()
            .filter(|f| out(self.git(".", ["ls-files", "-s", "--", f])).is_some_and(|s| s.starts_with("160000")))
            .collect();
        if bumped.is_empty() {
            println!("x86sim: no submodule pointers to bump");
            return 0;
        }
        if dry {
            println!("would bump in x86sim: {}", bumped.join(" "));
            return 0;
        }
        let mut add = self.git(".", ["add", "--"]);
        add.args(&bumped);
        let mut commit = self.git(".", ["commit", "-q", "-m", &msg, "--"]);
        commit.args(&bumped);
        if !(run(add) && run(commit) && run(self.git(".", ["push", "-q"]))) {
            return 1;
        }
        println!("x86sim: {}", self.last("."));
        0
    }

    fn sync(&self, args: &[String]) -> i32 {
        let apply = args.iter().any(|a| a == "--apply");
        let only: Vec<&String> = args.iter().filter(|a| *a != "--apply").collect();
        for p in self.subs() {
            if !only.is_empty() && !only.contains(&&p) {
                continue;
            }
            let Some(url) = out(self.git(&p, ["remote", "get-url", "origin"])) else { continue };
            // not an x86sim fork: an upstream repo used unchanged (the pinned commit is darling's choice)
            if !(url.contains("github.com:x86sim/") || url.contains("github.com/x86sim/")) {
                continue;
            }
            let name = Path::new(&url).file_name().map(|n| n.to_string_lossy().trim_end_matches(".git").to_string()).unwrap_or_default();
            let fork = format!("repos/x86sim/{name}");
            let Some(parent) = gh(&["api", &fork, "--jq", ".parent.full_name // empty"]) else {
                println!("{p}: x86sim/{name} has no GitHub parent; skipped");
                continue;
            };
            let br = self.modcfg(&p, "branch").unwrap_or_else(|| "x86sim".into());
            let merge = self.modcfg(&p, "sync").is_some_and(|s| s == "merge");
            let r#ref = format!("refs/heads/{br}");
            if !quiet(self.git(&p, ["show-ref", "-q", "--verify", &r#ref])) && !quiet(self.git(&p, ["ls-remote", "-q", "--exit-code", "origin", &r#ref])) {
                // unchanged fork (no such branch): keep its default branch in sync on GitHub
                if apply {
                    let synced = gh(&["api", &fork, "--jq", ".default_branch"]).and_then(|pb| {
                        gh(&["api", "-X", "POST", &format!("{fork}/merge-upstream"), "-f", &format!("branch={pb}"), "--jq", &format!("\"{p}: \\(.message)\"")])
                    });
                    println!("{}", synced.unwrap_or_else(|| format!("{p}: sync fork failed")));
                }
                continue;
            }
            let pb = gh(&["api", &format!("repos/{parent}"), "--jq", ".default_branch"]).unwrap_or_default();
            if !quiet(self.git(&p, ["remote", "get-url", "upstream"])) {
                quiet(self.git(&p, ["remote", "add", "upstream", &format!("https://github.com/{parent}.git")]));
            }
            if pb.is_empty() || !run(self.git(&p, ["fetch", "-q", "upstream", &pb])) || !run(self.git(&p, ["fetch", "-q", "origin", &br])) {
                println!("{p}: fetch failed");
                continue;
            }
            let (ours, theirs) = (format!("origin/{br}"), format!("upstream/{pb}"));
            let count = |range: String| out(self.git(&p, ["rev-list", "--count", &range])).unwrap_or_default();
            let (behind, ahead) = (count(format!("{ours}..{theirs}")), count(format!("{theirs}..{ours}")));
            if behind == "0" {
                println!("{p}: up to date with {parent}:{pb} ({ahead} ours)");
                continue;
            }
            if !apply {
                if quiet(self.git(&p, ["merge-tree", "--write-tree", &ours, &theirs])) {
                    println!("{p}: {behind} behind {parent}:{pb}, {ahead} ours, merges cleanly");
                } else {
                    println!("{p}: {behind} behind {parent}:{pb}, {ahead} ours, CONFLICTS:");
                    // (merge-tree fails on a conflict; its output is the tree, then the files, then a blank line)
                    let o = self.git(&p, ["merge-tree", "--write-tree", "--name-only", &ours, &theirs]).stderr(Stdio::null()).output();
                    for f in o.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default().lines().skip(1).take_while(|l| !l.is_empty()) {
                        println!("    {f}");
                    }
                }
                continue;
            }
            if self.branch(&p).as_deref() != Some(br.as_str()) || self.dirty(&p) {
                println!("{p}: not on a clean {br} branch; skipped");
                continue;
            }
            quiet(self.git(&p, ["merge", "-q", "--ff-only", &ours]));
            if merge {
                if quiet(self.git(&p, ["merge", "-q", "--no-edit", "-m", &format!("Merge {parent}:{pb}"), &theirs])) {
                    if run(self.git(&p, ["push", "-q", "origin", &br])) {
                        println!("{p}: merged {parent}:{pb} (+{behind}) and pushed");
                    }
                } else {
                    println!("{p}: merge of {parent}:{pb} CONFLICTS (aborted):");
                    self.conflicts(&p);
                    run(self.git(&p, ["merge", "--abort"]));
                }
            } else if quiet(self.git(&p, ["rebase", "-q", &theirs])) {
                if run(self.git(&p, ["push", "-q", &format!("--force-with-lease={br}"), "origin", &br])) {
                    println!("{p}: rebased onto {parent}:{pb} (+{behind}) and pushed");
                }
            } else {
                println!("{p}: rebase onto {parent}:{pb} CONFLICTS (aborted):");
                self.conflicts(&p);
                run(self.git(&p, ["rebase", "--abort"]));
            }
        }
        if apply {
            println!("then: x86sim repos commit -m '...' to bump the pointers");
        }
        0
    }
}

/// `x86sim repos [status|commit|upstream-sync] ARGS`; its exit status
pub fn main(args: &[String]) -> i32 {
    let r = Repo(crate::aot::repo_root());
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map_or("status", String::as_str) {
        "status" => r.status(),
        "commit" => r.commit(rest),
        "upstream-sync" | "sync" => r.sync(rest),
        _ => {
            eprintln!("{HELP}");
            2
        }
    }
}
