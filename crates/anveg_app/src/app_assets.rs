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
