using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Navigation;
using RadianceMusic.Native;
using Ffi = RadianceMusic.Native.Native;

namespace RadianceMusic.Pages;

/// <summary>
/// The beta's Settings (stage 4a, the owner's dialog "A Settings page"): what the Linux app keeps in its main
/// menu, in Windows' own place (the sidebar's gear), one section at a time (the owner's rule for long pages):
/// Playing (Autoplay), Storage (where the songs are kept, the space used, moving them) and Help (How to Use
/// It, What's New, Look for Updates, Report a Problem…, Rate Radiance Music, About) and Account (#1757: Liked Songs
/// and playlists on every device). Soft corners; every button with its icon.
/// </summary>
public sealed partial class SettingsPage : Page
{
    private static readonly string[] Sections = { "Playing", "Storage", "Help", "Account" };
    private static readonly string[] SectionGlyphs = { "\uE768", "\uE8B7", "\uE897", "\uE77B" };
    private EngineHub? hub;
    private readonly HelpWords w = Ffi.HelpWords();
    private readonly SelectorBar bar = new();
    private readonly StackPanel body = new() { Spacing = 16 };
    private StackPanel section = new() { Spacing = 12 };
    /// <summary>Where the section shows: a new one crossfades over the old (rule 16).</summary>
    private readonly Grid sections = new();
    private int shown;
    private readonly DispatcherTimer accountTimer = new() { Interval = TimeSpan.FromSeconds(3) };
    private AccountView? lastAccount;
    /// <summary>The sign-in address already opened in the browser (once each).</summary>
    private string? openedSignIn;

    /// <summary>The section open now (the screenshots' --act section:N).</summary>
    internal int Section
    {
        get => shown;
        set
        {
            if (value < 0 || value >= Sections.Length) return;
            bar.SelectedItem = bar.Items[value];
        }
    }

    public SettingsPage()
    {
        InitializeComponent();
        NavigationCacheMode = NavigationCacheMode.Required;
        body.Children.Add(PageKit.Title("Settings"));
        for (var i = 0; i < Sections.Length; i++) bar.Items.Add(new SelectorBarItem { Text = Sections[i], Icon = new FontIcon { Glyph = SectionGlyphs[i] } });
        bar.SelectionChanged += (_, _) =>
        {
            shown = Math.Max(0, bar.Items.IndexOf(bar.SelectedItem));
            section = new StackPanel { Spacing = 12 };
            Render();
            Motion.Crossfade(sections, section);
        };
        body.Children.Add(bar);
        sections.Children.Add(section);
        body.Children.Add(sections);
        Content = PageKit.Column(body);
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        if (hub == null && e.Parameter is EngineHub h)
        {
            hub = h;
            hub.Change += kind =>
            {
                if (kind == ChangeKind.Storage && shown == 1) Render();
                if (kind == ChangeKind.Rating && shown == 3 && !hub.Engine.Account().Equals(lastAccount)) Render();
            };
            // Account's line follows the sync ("Synced 2 min ago", "Waiting for internet…") while it shows
            accountTimer.Tick += (_, _) =>
            {
                if (shown != 3 || hub == null) return;
                // who's signed in, read again: a sign-in the account no longer takes (signed out elsewhere) shows
                hub.Engine.AccountCheck();
                if (!hub.Engine.Account().Equals(lastAccount)) Render();
            };
            accountTimer.Start();
        }
        if (bar.SelectedItem == null) bar.SelectedItem = bar.Items[0];
        else Render();
    }

    private void Render()
    {
        if (hub == null) return;
        section.Children.Clear();
        switch (shown)
        {
            case 0: Playing(); break;
            case 1: Storage(); break;
            case 3: Account(); break;
            default: Help(); break;
        }
    }

    private static Border Card(UIElement content) => new()
    {
        Child = content,
        CornerRadius = new CornerRadius(12),
        Padding = new Thickness(20, 16, 20, 16),
        Background = (Brush)Application.Current.Resources["CardBackgroundFillColorDefaultBrush"],
    };

    // ---- Playing

    private void Playing()
    {
        var autoplay = new ToggleSwitch { Header = w.Autoplay, IsOn = hub!.Engine.Autoplay() };
        autoplay.Toggled += (_, _) => hub.Engine.SetAutoplay(autoplay.IsOn);
        section.Children.Add(Card(autoplay));
        section.Children.Add(Card(BetweenSongs()));
        // Sing's own (#1758): its microphone, and what was recorded
        var karaoke = new StackPanel { Spacing = 8 };
        karaoke.Children.Add(PageKit.Subtitle("Karaoke"));
        karaoke.Children.Add(PageKit.IconButton("\uE720", "Microphone…", () => _ = Dialogs.MicrophoneDialog.Show(hub!, XamlRoot)));
        karaoke.Children.Add(PageKit.IconButton("\uE7C8", "Karaoke Recordings…", () => _ = Dialogs.RecordingsDialog.Show(hub!, XamlRoot)));
        section.Children.Add(Card(karaoke));
    }

    /// <summary>
    /// Between Songs (stage 4a-2, the Linux app's main-menu section): No Transition, Crossfade or DJ Mix (by the Beat),
    /// and the crossfade length (1 to 12 s, saved once the slider rests, as the Mixer's effects). The slider dims with
    /// No Transition (it's there, only not used).
    /// </summary>
    private StackPanel BetweenSongs()
    {
        var panel = new StackPanel { Spacing = 10 };
        var modes = new RadioButtons { Header = w.BetweenSongs };
        foreach (var choice in new[] { w.NoTransition, w.Crossfade, w.DjMix }) modes.Items.Add(choice);
        modes.SelectedIndex = hub!.Engine.Transition() switch { TransitionMode.Crossfade => 1, TransitionMode.DjMix => 2, _ => 0 };
        var label = new TextBlock { Text = Ffi.FadeLabel(hub.Engine.Fade()), Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"] };
        var fade = new Slider { Minimum = 1, Maximum = 12, StepFrequency = 1, Value = hub.Engine.Fade(), IsThumbToolTipEnabled = false, Width = 320, HorizontalAlignment = HorizontalAlignment.Left };
        fade.IsEnabled = modes.SelectedIndex != 0;
        modes.SelectionChanged += (_, _) =>
        {
            var mode = modes.SelectedIndex switch { 1 => TransitionMode.Crossfade, 2 => TransitionMode.DjMix, _ => TransitionMode.Off };
            if (mode == hub.Engine.Transition()) return;
            hub.Engine.SetTransition(mode);
            fade.IsEnabled = mode != TransitionMode.Off;
        };
        var later = DispatcherQueue.CreateTimer();
        later.Interval = TimeSpan.FromMilliseconds(120);
        later.IsRepeating = false;
        later.Tick += (_, _) => hub.Engine.SetFade(fade.Value);
        fade.ValueChanged += (_, e) =>
        {
            label.Text = Ffi.FadeLabel(e.NewValue);
            later.Stop();
            later.Start();
        };
        panel.Children.Add(modes);
        panel.Children.Add(label);
        panel.Children.Add(fade);
        return panel;
    }

    // ---- Storage (Task 11)

    private void Storage()
    {
        var st = hub!.Engine.Storage();
        if (st.Counting && !st.Moving && st.Rows.Length == 0 && !counted)
        {
            counted = true;
            hub.Engine.StorageCount();
        }
        var kept = new StackPanel { Spacing = 8 };
        kept.Children.Add(PageKit.Subtitle(w.KeptGroup));
        kept.Children.Add(new TextBlock { Text = w.Folder, Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"] });
        kept.Children.Add(new TextBlock { Text = st.Folder, IsTextSelectionEnabled = true, TextWrapping = TextWrapping.Wrap, Foreground = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"] });
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var change = PageKit.IconButton("", w.Change, () => _ = ChangeFolder(st.Folder));
        change.IsEnabled = !st.Moving;
        buttons.Children.Add(change);
        buttons.Children.Add(PageKit.IconButton("", w.OpenFolder, () => OpenFolder(st.Folder)));
        kept.Children.Add(buttons);
        section.Children.Add(Card(kept));

        var space = new StackPanel { Spacing = 8 };
        space.Children.Add(PageKit.Subtitle(w.SpaceGroup));
        space.Children.Add(PageKit.Note(st.Total));
        foreach (var r in st.Rows)
        {
            var row = new Grid { ColumnSpacing = 12 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var words = new StackPanel();
            words.Children.Add(new TextBlock { Text = r.Title });
            if (r.Subtitle.Length > 0) words.Children.Add(new TextBlock { Text = r.Subtitle, Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"], Foreground = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"] });
            var size = new TextBlock { Text = r.Size, VerticalAlignment = VerticalAlignment.Center };
            Grid.SetColumn(size, 1);
            row.Children.Add(words);
            row.Children.Add(size);
            space.Children.Add(row);
        }
        section.Children.Add(Card(space));
    }

    private bool counted;

    private static void OpenFolder(string folder)
    {
        try
        {
            Directory.CreateDirectory(folder);
            System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo("explorer.exe", $"\"{folder}\"") { UseShellExecute = false });
        }
        catch (Exception e)
        {
            Crash.Note("open the music folder: " + e.Message);
        }
    }

    /// <summary>Change…: a folder picked (Windows' own picker), then "Move your songs?" as the Linux app asks.</summary>
    private async Task ChangeFolder(string from)
    {
        var picker = new Windows.Storage.Pickers.FolderPicker { SuggestedStartLocation = Windows.Storage.Pickers.PickerLocationId.MusicLibrary };
        picker.FileTypeFilter.Add("*");
        if (App.Window != null) WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(App.Window));
        var chosen = await picker.PickSingleFolderAsync();
        if (chosen == null) return;
        await ConfirmMove(from, chosen.Path);
    }

    /// <summary>"Move your songs?" for `chosen` (the screenshots' --act storage-move:PATH comes here too).</summary>
    internal async Task ConfirmMove(string from, string chosen)
    {
        var to = Ffi.StorageTarget(chosen);
        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = w.MoveTitle,
            Content = new TextBlock { Text = Ffi.MoveText(from, to), TextWrapping = TextWrapping.Wrap },
            PrimaryButtonText = w.MoveWord,
            CloseButtonText = w.Cancel,
            DefaultButton = ContentDialogButton.Primary,
            CornerRadius = new CornerRadius(16),
        };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary) hub!.Engine.MoveMusic(to);
    }

    // ---- Account (#1757)

    private void Account()
    {
        var a = hub!.Engine.Account();
        lastAccount = a;
        // the browser's sign-in: opened here, once
        if (a.SignInUrl is { } url && url != openedSignIn)
        {
            openedSignIn = url;
            _ = Windows.System.Launcher.LaunchUriAsync(new Uri(url));
        }
        var box = new StackPanel { Spacing = 8 };
        box.Children.Add(PageKit.Subtitle("Your Radiance account"));
        box.Children.Add(PageKit.Note("Your Liked Songs and playlists, the same on every computer and phone you sign in on."));
        if (!a.SignedIn)
        {
            box.Children.Add(new TextBlock { Text = "Not signed in", Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"], Margin = new Thickness(0, 8, 0, 0) });
            box.Children.Add(PageKit.Note(a.Line));
            if (a.Error.Length > 0 && a.Busy.Length == 0)
            {
                var failed = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
                failed.Children.Add(new FontIcon { Glyph = "\uE7BA", FontSize = 14, Foreground = (Brush)Application.Current.Resources["SystemFillColorCautionBrush"] });
                failed.Children.Add(new TextBlock { Text = "Sign-in didn't finish. " + a.Error, TextWrapping = TextWrapping.Wrap, MaxWidth = 700, Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"] });
                box.Children.Add(failed);
            }
            if (a.Busy.Length > 0)
            {
                box.Children.Add(PageKit.Note(a.Busy));
                box.Children.Add(PageKit.IconButton("\uE711", w.CancelSignIn, () => hub.Engine.CancelSignIn()));
            }
            else
            {
                box.Children.Add(PageKit.IconButton("\uE77B", "Sign in with Google", () => hub.Engine.AccountSignIn(), accent: true));
                box.Children.Add(PageKit.Note("Opens your browser. Your ratings use this sign-in too."));
            }
        }
        else
        {
            box.Children.Add(new TextBlock { Text = a.Name, Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"], Margin = new Thickness(0, 8, 0, 0) });
            if (a.Email != a.Name) box.Children.Add(PageKit.Note(a.Email));
            var line = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
            if (a.Problem) line.Children.Add(new FontIcon { Glyph = "\uE7BA", FontSize = 14, Foreground = (Brush)Application.Current.Resources["SystemFillColorCautionBrush"] });
            line.Children.Add(new TextBlock { Text = a.Line, TextWrapping = TextWrapping.Wrap, Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"] });
            box.Children.Add(line);
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(0, 8, 0, 0) };
            if (!a.SyncOn)
            {
                buttons.Children.Add(PageKit.IconButton("\uE895", "Turn On Sync", () => { hub.Engine.SyncTurnOn(); Render(); }, accent: true));
            }
            else if (a.Held)
            {
                box.Children.Add(PageKit.Note("Keep Them puts them back on your account. Remove Here Too moves their saved files to the Recycle Bin."));
                buttons.Children.Add(PageKit.IconButton("\uEB51", "Keep Them", () => hub.Engine.SyncDecide(false, a.HeldSet), accent: true));
                buttons.Children.Add(PageKit.IconButton("\uE74D", "Remove Here Too", () => hub.Engine.SyncDecide(true, a.HeldSet)));
            }
            else
            {
                var now = PageKit.IconButton("\uE72C", "Sync Now", () => hub.Engine.SyncNow());
                now.IsEnabled = !a.Syncing;
                buttons.Children.Add(now);
            }
            buttons.Children.Add(PageKit.IconButton("\uF3B1", w.SignOut, () =>
            {
                hub.Engine.SignOut();
                Render();
            }));
            box.Children.Add(buttons);
            box.Children.Add(PageKit.Note("Signed out, your Liked Songs and playlists stay on this computer as they are; they just stop syncing."));
        }
        section.Children.Add(Card(box));
    }

    // ---- Help

    private void Help()
    {
        var help = new StackPanel { Spacing = 8 };
        help.Children.Add(PageKit.IconButton("", w.GuideTitle, () => _ = Dialogs.GuideDialog.Show(hub!, XamlRoot)));
        // Share Songs with a Phone (stage 4b; the Linux app's main menu has it, the guide's fifth card says it's here)
        help.Children.Add(PageKit.IconButton("\uE8EA", Ffi.ShareWords().Menu, () => _ = Dialogs.ShareDialog.Show(hub!, XamlRoot)));
        // Servers… (stage 4c; the Linux app's main menu has it, beside Share Songs with a Phone)
        help.Children.Add(PageKit.IconButton("\uE968", Ffi.ServerWords().Menu, () => _ = Dialogs.ServersDialog.Show(hub!, XamlRoot)));
        help.Children.Add(PageKit.IconButton("", w.WhatsNew, () => _ = Dialogs.WhatsNewDialog.Show(XamlRoot)));
        help.Children.Add(PageKit.IconButton("", w.Look, () => hub!.Engine.LookForUpdates(true)));
        help.Children.Add(PageKit.IconButton("", w.ReportTitle + "…", () => _ = Dialogs.ReportDialog.Show(hub!, XamlRoot)));
        help.Children.Add(PageKit.IconButton("", w.RateTitle, () => _ = Dialogs.RatingDialog.Show(hub!, XamlRoot, false)));
        section.Children.Add(Card(help));

        var about = new StackPanel { Spacing = 6 };
        about.Children.Add(PageKit.Subtitle(Flavor.IsNative ? $"{w.AppName} {Flavor.Version}" : $"{w.AppName} (beta) {Ffi.BetaVersion()}"));
        about.Children.Add(PageKit.Note(w.AboutText));
        about.Children.Add(PageKit.Note($"{w.Developer} · {w.Copyright} · GPL-3.0"));
        var links = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4 };
        links.Children.Add(new HyperlinkButton { Content = "GitHub", NavigateUri = new Uri(w.Website) });
        links.Children.Add(new HyperlinkButton { Content = w.ReportIssue, NavigateUri = new Uri(w.Issues) });
        about.Children.Add(links);
        about.Children.Add(new TextBlock { Text = w.CreditsMusic, Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"], Margin = new Thickness(0, 8, 0, 0) });
        about.Children.Add(Credits(w.Sources));
        about.Children.Add(new TextBlock { Text = w.CreditsBuilt, Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"] });
        about.Children.Add(Credits(w.BuiltWith));
        section.Children.Add(Card(about));
    }

    /// <summary>"Name https://…" pairs as links.</summary>
    private static StackPanel Credits(string[] pairs)
    {
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4 };
        foreach (var p in pairs)
        {
            var at = p.LastIndexOf(' ');
            if (at <= 0) continue;
            row.Children.Add(new HyperlinkButton { Content = p[..at], NavigateUri = new Uri(p[(at + 1)..]) });
        }
        return row;
    }
}
