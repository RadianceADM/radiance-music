using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;
using RadianceMusic.Native;
using RadianceMusic.Pages;

namespace RadianceMusic;

public sealed partial class MainWindow : Window
{
    private readonly EngineHub hub;
    private readonly DispatcherTimer noticeTimer = new() { Interval = TimeSpan.FromSeconds(10) };
    private readonly DispatcherTimer toastTimer = new() { Interval = TimeSpan.FromSeconds(4) };
    private readonly Queue<string> toasts = new();
    private readonly NavigationViewItem downloadingItem;
    private string page = "home";
    private readonly Controls.QueuePanel side;
    private object? what;

    /// <summary>The window can be seen (not minimised, not in the tray), and when that changes.</summary>
    internal bool Seen { get; private set; } = true;

    /// <summary>Now Playing's beat now (the screenshots' check that the background follows it).</summary>
    internal string Beat => Pages.Content is NowPlayingPage np ? np.Beat : "not on Now Playing";
    internal event Action? SeenChanged;

    private void Look()
    {
        var seen = AppWindow.IsVisible && AppWindow.Presenter is not Microsoft.UI.Windowing.OverlappedPresenter { State: Microsoft.UI.Windowing.OverlappedPresenterState.Minimized };
        if (seen == Seen) return;
        Seen = seen;
        App.Trace($"window seen: {seen}");
        SeenChanged?.Invoke();
    }

    internal MainWindow(EngineHub hub)
    {
        this.hub = hub;
        InitializeComponent();
        // the native build (stage 5): "Radiance Music", no Beta mark
        Title = Flavor.Name;
        if (Flavor.IsNative) BetaMark.Visibility = Visibility.Collapsed;
        SystemBackdrop = new Microsoft.UI.Xaml.Media.MicaBackdrop();
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        var icon = Path.Combine(AppContext.BaseDirectory, "radiance-music.ico");
        if (File.Exists(icon))
        {
            AppWindow.SetIcon(icon);
            TitleIcon.Source = new BitmapImage(new Uri(icon));
        }
        if (Program.Dev.Shot != null || Program.Dev.PlayTest)
            AppWindow.Resize(new Windows.Graphics.SizeInt32(Program.Dev.Width, Program.Dev.Height));
        noticeTimer.Tick += (_, _) => { noticeTimer.Stop(); Notice.IsOpen = false; };
        toastTimer.Tick += (_, _) => { toastTimer.Stop(); Toast.IsOpen = false; NextToast(); };
        Toast.Closed += (_, _) => { toastTimer.Stop(); NextToast(); };
        RenderPlaylists();
        RenderServers();
        // Splitting… (stage 3): the cores it may use, Pause Splitting, at the sidebar's foot
        // Downloading (owner, 2026-11-07): the liked songs not saved yet, with how many; always there
        downloadingItem = new NavigationViewItem { Content = hub.Engine.Downloading().Title, Tag = "downloading", Icon = new FontIcon { Glyph = "\uE896" } };
        // Sing (#1758): here at every width (the bar's own button comes where there's room)
        Nav.FooterMenuItems.Add(new NavigationViewItem { Content = "Sing", Tag = "sing", Icon = new FontIcon { Glyph = "\uE720" } });
        Nav.FooterMenuItems.Add(downloadingItem);
        Nav.FooterMenuItems.Add(new NavigationViewItem { Content = Native.Native.BetaWords().SplittingDialog, Tag = "splitting", Icon = new FontIcon { Glyph = "\uE8C6" }, SelectsOnInvoked = false });
        // "New Playlist" isn't a page (it asks for the name): it acts when clicked, it's never selected
        Nav.ItemInvoked += (_, e) =>
        {
            if (e.InvokedItemContainer is NavigationViewItem { Tag: "new-playlist" }) Show("new-playlist");
            if (e.InvokedItemContainer is NavigationViewItem { Tag: "splitting" }) { var opened = Dialogs.SplittingDialog.Open(hub, Content.XamlRoot); }
        };
        hub.Change += OnChange;
        {
            var hw = Native.Native.HelpWords();
            OfflineWord.Text = hw.Offline;
            ToolTipService.SetToolTip(OfflinePill, hw.OfflineTip);
            ShowOnline();
        }
        // minimised or in the tray: nothing per frame (Now Playing's beat stops, as GTK's tick behind other apps)
        AppWindow.Changed += (_, _) => Look();
        VisibilityChanged += (_, _) => Look();
        Bar = new Controls.PlayerBar(hub);
        BarHost.Content = Bar;
        // the side panel (Queue | Lyrics): beside the page from 1300 px, over it below (as the GTK app's)
        side = new Controls.QueuePanel(hub);
        // Now Playing's lyrics column decides the panel's Lyrics tab (as the GTK app's)
        Pages.Navigated += (_, e) =>
        {
            if (e.Content is NowPlayingPage np)
            {
                np.ShowsLyricsChanged -= SyncLyricsTab;
                np.ShowsLyricsChanged += SyncLyricsTab;
            }
            SyncLyricsTab();
        };
        SideHost.Content = side;
        // F11: a music video fullscreen (or back); Esc: back from it
        var f11 = new Microsoft.UI.Xaml.Input.KeyboardAccelerator { Key = Windows.System.VirtualKey.F11 };
        f11.Invoked += (_, e) =>
        {
            if (Pages.Content is NowPlayingPage { HasVideo: true })
            {
                SetVideoFullscreen(!VideoFullscreen);
                e.Handled = true;
            }
        };
        var esc = new Microsoft.UI.Xaml.Input.KeyboardAccelerator { Key = Windows.System.VirtualKey.Escape };
        esc.Invoked += (_, e) =>
        {
            if (!VideoFullscreen) return;
            SetVideoFullscreen(false);
            e.Handled = true;
        };
        Root.KeyboardAccelerators.Add(f11);
        Root.KeyboardAccelerators.Add(esc);
        Root.KeyboardAcceleratorPlacementMode = Microsoft.UI.Xaml.Input.KeyboardAcceleratorPlacementMode.Hidden;
        Side.PaneOpened += (_, _) => side.Opened();
        Root.SizeChanged += (_, e) => Side.DisplayMode = e.NewSize.Width >= 1300 ? SplitViewDisplayMode.Inline : SplitViewDisplayMode.Overlay;
        // closing while music plays: it plays on (the tray icon brings the window back); else it quits
        AppWindow.Closing += (_, e) =>
        {
            if (!App.Quitting && hub.Engine.Now().Playing)
            {
                e.Cancel = true;
                AppWindow.Hide();
            }
            else
            {
                e.Cancel = true;
                App.Quit();
            }
        };
        Show("home");
    }

    /// <summary>The start's sunrise over the whole window (#55; none with animations off, or for screenshots unless --splash-at).</summary>
    internal Controls.Splash? Splash { get; private set; }

    /// <summary>The player bar (its Mixer pop-up: the screenshots' --act mixer-open).</summary>
    internal Controls.PlayerBar? Bar { get; private set; }

    internal void CoverWithSplash(bool forShots) => Splash = Controls.Splash.Cover(Root, forShots);

    /// <summary>A page by name: "home", "search", "playing", "liked", "history", "albums", "artists",
    /// "genres", "group" (`what`: (GroupKind, name)), "playlist:{id}", "new-playlist".</summary>
    public void Show(string name, object? subject = null)
    {
        if (VideoFullscreen && name != "playing") SetVideoFullscreen(false);
        if (name == "new-playlist")
        {
            _ = NewPlaylist();
            return;
        }
        var (type, args) = name switch
        {
            "search" => (typeof(SearchPage), (object)hub),
            "playing" => (typeof(NowPlayingPage), hub),
            "sing" => (typeof(SingPage), hub),
            "liked" => (typeof(LikedPage), hub),
            "history" => (typeof(HistoryPage), hub),
            "albums" => (typeof(LibraryPage), new PageArgs(hub, GroupKind.Albums)),
            "artists" => (typeof(LibraryPage), new PageArgs(hub, GroupKind.Artists)),
            "genres" => (typeof(LibraryPage), new PageArgs(hub, GroupKind.Genres)),
            "group" => (typeof(GroupPage), new PageArgs(hub, subject)),
            "settings" => (typeof(SettingsPage), hub),
            "downloading" => (typeof(DownloadingPage), hub),
            _ when name.StartsWith("playlist:") && long.TryParse(name["playlist:".Length..], out var id) => (typeof(PlaylistPage), new PageArgs(hub, id)),
            _ when name.StartsWith("server:") => (typeof(ServerPage), new PageArgs(hub, name["server:".Length..])),
            _ => (typeof(HomePage), hub),
        };
        var whatNow = args is PageArgs a ? a.What : null;
        var moved = Pages.CurrentSourcePageType != type || !Equals(what, whatNow);
        page = name;
        what = whatNow;
        if (moved) Pages.Navigate(type, args, new Microsoft.UI.Xaml.Media.Animation.EntranceNavigationTransitionInfo());
        // an album's, artist's or genre's songs: its grid's item stays the one lit
        var lit = name == "group" && subject is ValueTuple<GroupKind, string> g ? LibraryPage.KindName(g.Item1).ToLowerInvariant() : name;
        foreach (var item in Nav.MenuItems.OfType<NavigationViewItem>().Concat(Nav.FooterMenuItems.OfType<NavigationViewItem>()))
            if ((string)item.Tag == lit && !ReferenceEquals(Nav.SelectedItem, item)) Nav.SelectedItem = item;
    }

    private async Task NewPlaylist()
    {
        if (await Dialogs.NameDialog.NewPlaylist(hub, Content.XamlRoot, null) is { } id) Show("playlist:" + id);
    }

    /// <summary>Each joined Radiance Music Server under Library, after Genres (as the Linux app's sidebar, stage 4c),
    /// named as it's called; made again only when the list changed.</summary>
    private void RenderServers()
    {
        var rows = hub.Engine.Servers().Rows;
        var want = string.Join("\n", rows.Select(r => r.Address + "|" + r.Name));
        var have = string.Join("\n", Nav.MenuItems.OfType<NavigationViewItem>().Where(i => i.Tag is string t && t.StartsWith("server:")).Select(i => ((string)i.Tag)["server:".Length..] + "|" + i.Content));
        if (want == have) return;
        foreach (var old in Nav.MenuItems.OfType<NavigationViewItem>().Where(i => i.Tag is string t && t.StartsWith("server:")).ToList())
            Nav.MenuItems.Remove(old);
        var at = Nav.MenuItems.IndexOf(PlaylistsHeader);
        foreach (var r in rows)
        {
            var item = new NavigationViewItem { Content = r.Name, Tag = "server:" + r.Address, Icon = new FontIcon { Glyph = "\uE968" } };
            ToolTipService.SetToolTip(item, Native.Native.ServerSearchWords(r.Name, r.Address)[1]);
            Nav.MenuItems.Insert(at++, item);
        }
        // its page left when it's left
        if (page.StartsWith("server:") && !rows.Any(r => "server:" + r.Address == page)) Show("liked");
        foreach (var item in Nav.MenuItems.OfType<NavigationViewItem>())
            if ((string)item.Tag == page && !ReferenceEquals(Nav.SelectedItem, item)) Nav.SelectedItem = item;
    }

    /// <summary>The playlists under their heading, then "New Playlist" (as the GTK app's sidebar).</summary>
    private void RenderPlaylists()
    {
        foreach (var old in Nav.MenuItems.OfType<NavigationViewItem>().Where(i => i.Tag is string t && (t.StartsWith("playlist:") || t == "new-playlist")).ToList())
            Nav.MenuItems.Remove(old);
        foreach (var p in hub.Engine.Playlists())
        {
            var item = new NavigationViewItem { Content = p.Name, Tag = "playlist:" + p.Id, Icon = new FontIcon { Glyph = "\uE90B" } };
            ToolTipService.SetToolTip(item, p.Tip);
            Nav.MenuItems.Add(item);
        }
        Nav.MenuItems.Add(new NavigationViewItem { Content = "New Playlist", Tag = "new-playlist", Icon = new FontIcon { Glyph = "\uE710" }, SelectsOnInvoked = false });
        foreach (var item in Nav.MenuItems.OfType<NavigationViewItem>())
            if ((string)item.Tag == page && !ReferenceEquals(Nav.SelectedItem, item)) Nav.SelectedItem = item;
    }

    /// <summary>The app's own note (a link copied, a code copied), in turn with the engine's.</summary>
    internal void Say(string text)
    {
        toasts.Enqueue(text);
        NextToast();
    }

    /// <summary>No internet: the Linux app's Offline pill, its tooltip saying what still works.</summary>
    private void ShowOnline()
    {
        var offline = !hub.Engine.Online();
        Motion.Fade(OfflinePill, offline); // (rules 1, 15: in 150 ms, out 120 ms)
    }

    /// <summary>The engine's notes ("Liked “X”", "Added to “Y”"), one at a time, 4 s each.</summary>
    private void NextToast()
    {
        if (Toast.IsOpen || toasts.Count == 0) return;
        Toast.Message = toasts.Dequeue();
        Toast.IsOpen = true;
        toastTimer.Start();
    }

    /// <summary>Search, with `q` typed in (screenshots, Home's "Search for music").</summary>
    public void SearchFor(string q)
    {
        Show("search");
        (Pages.Content as SearchPage)?.Search(q);
    }

    /// <summary>Search, its box ready to type in (Home's "Search for music").</summary>
    public void FocusSearch()
    {
        Show("search");
        DispatcherQueue.TryEnqueue(() => (Pages.Content as SearchPage)?.FocusBox());
    }

    /// <summary>The player bar's Queue and Lyrics buttons: the side panel on that tab, or closed when it's showing it.</summary>
    public void ToggleSide(string tab)
    {
        if (tab == "lyrics" && !side.HasLyrics) return; // Now Playing shows them already (SyncLyricsTab)
        if (Side.IsPaneOpen && side.Tab == tab)
        {
            Side.IsPaneOpen = false;
            return;
        }
        side.Tab = tab;
        Side.IsPaneOpen = true;
    }

    /// <summary>A music video fills the screen (Now Playing): the window fullscreen, the title bar,
    /// sidebar, player bar and side panel away; or back as it was.</summary>
    public bool VideoFullscreen { get; private set; }

    public void SetVideoFullscreen(bool on)
    {
        if (on == VideoFullscreen) return;
        if (on && Pages.Content is not NowPlayingPage { HasVideo: true }) return;
        VideoFullscreen = on;
        AppWindow.SetPresenter(on ? AppWindowPresenterKind.FullScreen : AppWindowPresenterKind.Overlapped);
        AppTitleBar.Visibility = BarHost.Visibility = on ? Visibility.Collapsed : Visibility.Visible;
        Nav.IsPaneVisible = !on;
        if (on) Side.IsPaneOpen = false;
        (Pages.Content as NowPlayingPage)?.SetFullscreen(on);
    }

    /// <summary>The side panel and the page shown (DevActs: the screenshots).</summary>
    internal Controls.QueuePanel SidePanel => side;
    internal object? Page => Pages.Content;

    /// <summary>For the screenshots' log: the panel's open state, mode and tabs.</summary>
    public string SideState => $"open {Side.IsPaneOpen}, {Side.DisplayMode}, tab {side.Tab}, lyrics tab {side.HasLyrics}, page {Pages.Content?.GetType().Name}";

    /// <summary>The side panel open on `tab` (not toggled: the screenshots' --side).</summary>
    public void OpenSide(string tab)
    {
        if (tab == "lyrics" && !side.HasLyrics) return;
        side.Tab = tab;
        Side.IsPaneOpen = true;
    }

    /// <summary>The side panel's Lyrics tab comes and goes with Now Playing's own lyrics column.</summary>
    private void SyncLyricsTab()
    {
        var playing = Pages.Content as NowPlayingPage;
        side.HasLyrics = SideTabs.HasLyrics(playing != null, playing?.ShowsLyrics ?? false);
    }

    public void BringToFront()
    {
        AppWindow.Show();
        Win32.SetForegroundWindow(WinRT.Interop.WindowNative.GetWindowHandle(this));
    }

    private void OnNav(NavigationView sender, NavigationViewSelectionChangedEventArgs e)
    {
        if (e.IsSettingsSelected) Show("settings");
        else if (e.SelectedItem is NavigationViewItem { Tag: string name } && (name != page || what != null)) Show(name);
    }

    private void OnChange(ChangeKind what)
    {
        // the score of a song sung, when Sing was left as it ended
        if (what == ChangeKind.Sing && Pages.Content is not SingPage && hub.Engine.Sing().Card is { } sung)
        {
            hub.Engine.SingCardSeen();
            Say($"{sung.Title}: {sung.Score}. {sung.Line}");
        }
        if (what == ChangeKind.Playlists) RenderPlaylists();
        if (what == ChangeKind.Servers) RenderServers();
        if (what == ChangeKind.Liked) downloadingItem.Content = hub.Engine.Downloading().Title;
        if (what == ChangeKind.Online) ShowOnline();
        if (what == ChangeKind.Toast)
        {
            while (hub.Engine.Toast() is { } t) toasts.Enqueue(t);
            NextToast();
        }
        if (what != ChangeKind.Problem) return;
        if (hub.Engine.Problem() is not { } problem) return;
        // as the GTK app's toasts: it stopped: Try Again, 10 s; it went on to the next song: 4 s, no button
        Notice.Message = problem.Text;
        Notice.ActionButton.Visibility = problem.Retry ? Visibility.Visible : Visibility.Collapsed;
        Notice.IsOpen = true;
        noticeTimer.Stop();
        noticeTimer.Interval = TimeSpan.FromSeconds(problem.Retry ? 10 : 4);
        noticeTimer.Start();
    }

    private void OnTryAgain(object sender, RoutedEventArgs e)
    {
        Notice.IsOpen = false;
        hub.Engine.Retry();
    }
}
