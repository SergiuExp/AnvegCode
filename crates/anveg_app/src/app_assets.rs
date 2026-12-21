//! The app's icons: gpui-kit's default component set, plus the few Lucide
//! icons the app uses beyond it (each adds its SVG, a few hundred bytes).

use std::borrow::Cow;

use gpui_kit::{AssetSource, SharedString};

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        Brain,
        FoldVertical,
        CircleStop,
        Eraser,
        Minimize2,
        // The Files tree (`file_icons`) and its toolbar.
        FileCode,
        FileBraces,
        FileCog,
        FileLock,
        FileImage,
        FileTerminal,
        FileArchive,
        FileSpreadsheet,
        FileDiff,
        FileMusic,
        FileVideoCamera,
        FileType,
        FilePlus,
        FolderPlus,
        ChevronsDownUp,
        // The Git tab's List / Tree switch.
        List,
        FolderTree,
        // The session bar's plan usage meter, and a reached limit.
        Gauge,
        Hourglass,
        // Toolbar command icons (`command_icons`), beyond the default set.
        Bug,
        Hammer,
        FlaskConical,
        ListChecks,
        Paintbrush,
        Rocket,
        Upload,
        Download,
        Package,
        Server,
        Database,
        Container,
        GitBranch,
        Zap,
        Sparkles,
        ShieldCheck,
        Wrench,
        Code,
        // Recent windows (File ▸ Open Recent, the welcome window).
        AppWindowMac,
        // Find in Files.
        TextSearch,
        FileSearch,
        WholeWord,
        Regex,
        Funnel,
        // The project switcher's button.
        Folders,
        // The three-pane merge (take yours » / « take theirs, its header).
        ChevronsRight,
        ChevronsLeft,
        GitMergeConflict,
        // Menu icons: the Files tab's right-click menu.
        FileInput,
        AtSign,
        PencilLine,
        SquarePlus,
        ClipboardCopy,
        Trash,
        // A terminal's right-click menu (Copy is in the default set).
        ClipboardPaste,
        // Show History and its commits' menu.
        FileClock,
        FolderClock,
        ArchiveRestore,
        GitCommitHorizontal,
        Hash,
        // A session's right-click menu, and New Session in Worktree.
        MessageCircle,
        Columns2,
        GitFork,
        GitBranchPlus,
        // A project tab's menu.
        AppWindow,
        SquareArrowOutUpRight,
        // The session bar's ⋯ menu.
        ChartColumn,
        FilePen,
        ScrollText,
        FileOutput,
        Rewind,
        BrushCleaning,
        MessageCircleQuestionMark,
        // The editor and diff tabs' right-click menu.
        SquareX,
        ArrowLeftToLine,
        ArrowRightToLine,
        CopyX,
        // A branch's menu (Git ▸ Branches).
        ArrowRightLeft,
        GitMerge,
        GitPullRequestArrow,
        CloudUpload,
    ]
);

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::assets::IconName;

    /// Every `IconName::…` written in the app's source is in its assets.
    /// An icon left out draws as nothing, with no error.
    #[test]
    fn every_icon_the_app_uses_is_bundled() -> anyhow::Result<()> {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut used = std::collections::BTreeSet::new();
        // Every .rs file, in sub-folders (`git_panel/…`) too.
        let mut dirs = vec![src];
        let mut files = Vec::new();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir)? {
                let path = entry?.path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    files.push(path);
                }
            }
        }
        for path in files {
            if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path)?;
                for (i, _) in text.match_indices("IconName::") {
                    let name: String = text[i + "IconName::".len()..]
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric())
                        .collect();
                    if name.starts_with(|c: char| c.is_ascii_uppercase()) && name != "ALL" {
                        used.insert(name);
                    }
                }
            }
        }
        assert!(used.len() > 20, "found only {used:?}");
        let missing: Vec<&String> = used
            .iter()
            .filter(|name| {
                let icon = IconName::ALL.iter().find(|i| format!("{i:?}") == **name);
                !icon.is_some_and(|i| matches!(AppAssets.load(&i.path()), Ok(Some(_))))
            })
            .collect();
        assert!(missing.is_empty(), "not in app_assets.rs or gpui-kit's defaults: {missing:?}");
        Ok(())
    }
}
