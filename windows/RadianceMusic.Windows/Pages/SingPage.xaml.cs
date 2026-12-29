using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Navigation;
using Microsoft.UI.Xaml.Shapes;
using RadianceMusic.Controls;
using RadianceMusic.Native;
using Ffi = RadianceMusic.Native.Native;

namespace RadianceMusic.Pages;

/// <summary>
/// Sing (#1758), as the Linux app's (src/ui/sing_page.rs), in Windows' own look: the line sung now, big, with its
/// words lit, and the next; the pitch lane (the song's notes as soft bars, your voice as a line); the mic's level; and
/// the bar: Key, Transpose, Auto-tune, Reverb, Guide Voice, Mic Level, Record. Headphones or Speakers is asked the
/// first time, a song not split yet is split first, and a song sung to its end shows its score. The engine does the
/// singing (controller/sing.rs); the page draws. Another page opened: the mic is off.
/// </summary>
public sealed partial class SingPage : Page
{
    private EngineHub? hub;
    private readonly TextBlock title = new() { Style = (Style)Application.Current.Resources["SubtitleTextBlockStyle"], TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.NoWrap, VerticalAlignment = VerticalAlignment.Center };
    private readonly InfoBar banner = new() { IsClosable = false, Severity = InfoBarSeverity.Warning, CornerRadius = new CornerRadius(12) };
    private readonly Grid stage = new();
    private readonly Grid singing = new() { RowSpacing = 14 };
    private readonly StackPanel asking = Middle(), unsplit = Middle();
    private readonly Run lit = new(), rest = new();
    private readonly TextBlock now = new() { TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Center, FontWeight = Microsoft.UI.Text.FontWeights.ExtraBold };
    private readonly TextBlock next = new() { TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Center, FontWeight = Microsoft.UI.Text.FontWeights.Bold, Opacity = 0.5 };
    private readonly Canvas lane = new();
    private readonly Border laneBox;
    private readonly List<Rectangle> bars = new();
    private readonly Microsoft.UI.Xaml.Shapes.Path voice = new() { StrokeThickness = 4, StrokeStartLineCap = PenLineCap.Round, StrokeEndLineCap = PenLineCap.Round, StrokeLineJoin = PenLineJoin.Round, Stroke = Brush("AccentFillColorDefaultBrush") };
    private readonly Rectangle moment = new() { Width = 2, RadiusX = 1, RadiusY = 1, Fill = Brush("TextFillColorTertiaryBrush") };
    private readonly ProgressBar meter = new() { Minimum = 0, Maximum = 1, VerticalAlignment = VerticalAlignment.Center };
    private readonly TextBlock score = new() { VerticalAlignment = VerticalAlignment.Center, Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"] };
    private readonly WrapRow bar = new();
    private readonly Grid top;
    private readonly Button done, mic;
    private readonly TextBlock keyText = new(), transposeText = new() { VerticalAlignment = VerticalAlignment.Center, MinWidth = 88, TextAlignment = TextAlignment.Center };
    private readonly List<Button> keys = new();
    private readonly Flyout keyFlyout = new(), tuneFlyout = new();
    private Button keyButton = null!, tuneButton = null!, lower = null!, raise = null!, splitButton = null!;
    private readonly ToggleSwitch tune = new() { Header = "Auto-tune" };
    private readonly Slider strength = Percent("Strength (gentle to hard)"), humanize = Percent("Humanize (keeps your vibrato)"), reverb = Percent("Reverb on your voice"), guide = Percent("Guide voice (the song's singer)");
    private readonly Slider gain = new() { Header = "Mic level (dB)", Minimum = -12, Maximum = 12, StepFrequency = 1, Width = 260 };
    private readonly Microsoft.UI.Xaml.Controls.Primitives.ToggleButton record = new(), hear = new();
    private readonly TextBlock recordText = new();
    private readonly TextBlock splitNote = PageKit.Note();
    private readonly ProgressRing splitRing = new() { IsActive = false, Width = 32, Height = 32, Visibility = Visibility.Collapsed };
    private readonly Border card = new() { Visibility = Visibility.Collapsed, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, CornerRadius = new CornerRadius(20), Padding = new Thickness(36, 28, 36, 28), Background = Brush("SolidBackgroundFillColorBaseBrush"), BorderBrush = Brush("CardStrokeColorDefaultBrush"), BorderThickness = new Thickness(1) };
    private readonly TextBlock cardTitle = new() { TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Center, Style = (Style)Application.Current.Resources["SubtitleTextBlockStyle"], MaxWidth = 380 };
    private readonly TextBlock cardScore = new() { FontSize = 64, FontWeight = Microsoft.UI.Text.FontWeights.ExtraBold, HorizontalAlignment = HorizontalAlignment.Center };
    private readonly TextBlock cardLine = new() { HorizontalAlignment = HorizontalAlignment.Center };
    private readonly DispatcherQueueTimer frames, cardAway, voiceLater;
    private LineView[] lines = Array.Empty<LineView>();
    private bool setting, open;
    private (uint Line, uint Chars) litNow = (uint.MaxValue, 0);

    private static Brush Brush(string name) => (Brush)Application.Current.Resources[name];

    private static StackPanel Middle() => new() { Spacing = 14, MaxWidth = 520, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, Visibility = Visibility.Collapsed };

    private static Slider Percent(string header) => new() { Header = header, Minimum = 0, Maximum = 100, StepFrequency = 5, Width = 260 };

    public SingPage()
    {
        InitializeComponent();
        NavigationCacheMode = NavigationCacheMode.Required;
        frames = Every(33, true, Frame_);
        cardAway = Every(10_000, false, () => hub?.Engine.SingCardSeen()); // the next song may be on already
        voiceLater = Every(60, false, SendVoice);

        // the top: done, the song, the score so far, the microphone
        top = new Grid { ColumnSpacing = 12 };
        foreach (var w in new[] { GridLength.Auto, new GridLength(1, GridUnitType.Star), GridLength.Auto, GridLength.Auto }) top.ColumnDefinitions.Add(new ColumnDefinition { Width = w });
        done = PageKit.IconButton("\uE72B", "Done Singing", () => App.Window?.Show("playing"));
        ToolTipService.SetToolTip(done, "Stop singing: back to Now Playing");
        mic = PageKit.IconButton("\uE720", "Microphone…", () => _ = Dialogs.MicrophoneDialog.Show(hub!, XamlRoot));
        ToolTipService.SetToolTip(mic, "Microphone settings: input, output, delay");
        AutomationProperties.SetName(mic, "Microphone settings");
        ToolTipService.SetToolTip(score, "Your score so far");
        foreach (var (e, i) in new FrameworkElement[] { done, title, score, mic }.Select((e, i) => (e, i)))
        {
            Grid.SetColumn(e, i);
            top.Children.Add(e);
        }

        // singing: the words, the lane, the meter
        now.Inlines.Add(lit);
        now.Inlines.Add(rest);
        lit.Foreground = Brush("AccentTextFillColorPrimaryBrush");
        var words = new StackPanel { Spacing = 14, VerticalAlignment = VerticalAlignment.Center };
        words.Children.Add(now);
        words.Children.Add(next);
        var wordsBox = new Grid();
        wordsBox.Children.Add(words);
        // a long line in a small window scrolls; it never pushes the bar away
        var scroll = new ScrollViewer { Content = wordsBox, HorizontalScrollMode = ScrollMode.Disabled, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
        scroll.SizeChanged += (_, e) => wordsBox.MinHeight = e.NewSize.Height;
        laneBox = new Border { Child = lane, CornerRadius = new CornerRadius(16), Background = Brush("CardBackgroundFillColorDefaultBrush") };
        lane.Children.Add(moment);
        lane.Children.Add(voice);
        lane.SizeChanged += (_, e) => lane.Clip = new RectangleGeometry { Rect = new Windows.Foundation.Rect(0, 0, e.NewSize.Width, e.NewSize.Height) };
        AutomationProperties.SetName(laneBox, "The song's notes, and your voice on them");
        var level = new Grid { ColumnSpacing = 10 };
        level.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        level.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        level.Children.Add(new FontIcon { Glyph = "\uE720", FontSize = 16 });
        Grid.SetColumn(meter, 1);
        level.Children.Add(meter);
        ToolTipService.SetToolTip(meter, "Your mic's level");
        AutomationProperties.SetName(meter, "Your mic's level");
        Rows(singing, (scroll, true), (laneBox, false), (level, false));

        // headphones or speakers (the first time)
        asking.Children.Add(Centred(PageKit.Subtitle("Headphones or Speakers?")));
        asking.Children.Add(Centred(PageKit.Note("With speakers, the mic can hear the song and howl. Sing then leaves your voice to the interface's own monitor (Hear Myself off) and guards against feedback. You can change it in Microphone settings.")));
        var answers = new WrapRow { Gap = 10, HorizontalAlignment = HorizontalAlignment.Center };
        answers.Children.Add(PageKit.IconButton("\uE7F6", "Headphones", () => hub?.Engine.SingListenOn(true), accent: true));
        answers.Children.Add(PageKit.IconButton("\uE7F5", "Speakers", () => hub?.Engine.SingListenOn(false)));
        asking.Children.Add(answers);

        // not split yet
        unsplit.Children.Add(Centred(PageKit.Subtitle("Split this song to sing it")));
        unsplit.Children.Add(Centred(PageKit.Note("Sing needs the song's Music and Vocals apart (a few seconds, on this computer). It starts by itself when they're ready.")));
        splitButton = PageKit.IconButton("\uE8C6", "Split and Sing", () => hub?.Engine.SingSplit(), accent: true);
        splitButton.HorizontalAlignment = HorizontalAlignment.Center;
        unsplit.Children.Add(splitButton);
        unsplit.Children.Add(splitRing);
        unsplit.Children.Add(Centred(splitNote));

        foreach (var s in new UIElement[] { singing, asking, unsplit }) stage.Children.Add(s);
        singing.Visibility = Visibility.Collapsed;

        // the score
        var sung = new StackPanel { Spacing = 10 };
        sung.Children.Add(cardTitle);
        sung.Children.Add(cardScore);
        sung.Children.Add(cardLine);
        var ok = PageKit.IconButton("\uE8FB", "OK", () => hub?.Engine.SingCardSeen(), accent: true);
        ok.HorizontalAlignment = HorizontalAlignment.Center;
        sung.Children.Add(ok);
        card.Child = sung;
        stage.Children.Add(card);

        MakeBar();
        banner.ActionButton = PageKit.IconButton("\uE7F6", "Use the Interface's Monitor", () => hub?.Engine.SingUseMonitor());

        var page = new Grid { RowSpacing = 12, Padding = new Thickness(24, 16, 24, 16) };
        Rows(page, (top, false), (banner, false), (stage, true), (bar, false));
        Content = page;
        SizeChanged += (_, e) => Fit(e.NewSize.Width, e.NewSize.Height);
    }

    private DispatcherQueueTimer Every(double ms, bool again, Action then)
    {
        var t = DispatcherQueue.CreateTimer();
        t.Interval = TimeSpan.FromMilliseconds(ms);
        t.IsRepeating = again;
        t.Tick += (_, _) => then();
        return t;
    }

    private static TextBlock Centred(TextBlock t)
    {
        t.TextAlignment = TextAlignment.Center;
        t.TextWrapping = TextWrapping.Wrap;
        return t;
    }

    private static void Rows(Grid g, params (FrameworkElement Child, bool Fills)[] rows)
    {
        foreach (var (child, fills) in rows)
        {
            Grid.SetRow(child, g.RowDefinitions.Count);
            g.RowDefinitions.Add(new RowDefinition { Height = fills ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });
            g.Children.Add(child);
        }
    }

    // ---- the bar

    private void MakeBar()
    {
        // Key: twelve major, twelve minor, or all notes
        var picker = new StackPanel { Spacing = 8 };
        var names = Ffi.SingNoteNames();
        foreach (var minor in new[] { false, true })
        {
            picker.Children.Add(new TextBlock { Text = minor ? "Minor" : "Major", Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"] });
            var grid = new Grid { ColumnSpacing = 4, RowSpacing = 4 };
            for (var i = 0; i < 6; i++) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(52) });
            for (var i = 0; i < 2; i++) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            for (var root = 0; root < 12; root++)
            {
                var key = root + (minor ? 12 : 0);
                var b = new Button { Content = names[root] + (minor ? "m" : ""), HorizontalAlignment = HorizontalAlignment.Stretch, Padding = new Thickness(0, 6, 0, 6) };
                AutomationProperties.SetName(b, names[root] + (minor ? " minor" : " major"));
                b.Click += (_, _) => PickKey(key);
                Grid.SetColumn(b, root % 6);
                Grid.SetRow(b, root / 6);
                grid.Children.Add(b);
                keys.Add(b);
            }
            picker.Children.Add(grid);
        }
        picker.Children.Add(PageKit.IconButton("\uE8A9", "All Notes (no key)", () => PickKey(-1)));
        keyButton = Opens("\uE8D6", keyText, "The song's key: auto-tune keeps your voice on its notes", picker, keyFlyout);

        lower = PageKit.IconButton("\uE738", "", () => hub?.Engine.SingTranspose(-1));
        raise = PageKit.IconButton("\uE710", "", () => hub?.Engine.SingTranspose(1));
        foreach (var (b, tip) in new[] { (lower, "Transpose down a semitone"), (raise, "Transpose up a semitone") })
        {
            ((StackPanel)b.Content).Children.RemoveAt(1);
            b.Padding = new Thickness(9, 8, 9, 8);
            ToolTipService.SetToolTip(b, tip);
            AutomationProperties.SetName(b, tip);
        }
        var transpose = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4 };
        transpose.Children.Add(lower);
        transpose.Children.Add(transposeText);
        transpose.Children.Add(raise);

        tuneButton = Opens("\uE9E9", new TextBlock { Text = "Auto-tune" }, "Auto-tune: on or off, how hard, how human", Column(tune, strength, humanize), tuneFlyout);
        var reverbButton = Opens("\uE7C4", new TextBlock { Text = "Reverb" }, "The room around your voice", Column(reverb), new Flyout());
        var guideButton = Opens("\uE77B", new TextBlock { Text = "Guide Voice" }, "The song's own singer, off to full", Column(guide), new Flyout());
        var gainButton = Opens("\uE767", new TextBlock { Text = "Mic Level" }, "How loud your voice is (dB)", Column(gain), new Flyout());

        var ear = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        ear.Children.Add(new FontIcon { Glyph = "\uE7F6", FontSize = 14 });
        ear.Children.Add(new TextBlock { Text = "Hear Myself" });
        hear.Content = ear;
        hear.Padding = new Thickness(14, 6, 14, 6);
        ToolTipService.SetToolTip(hear, "Your voice through the app, with auto-tune and reverb. Best with headphones: on speakers it can howl");
        hear.Click += (_, _) => hub?.Engine.SingHearMyself(hear.IsChecked == true);
        Motion.AddPressScale(hear);

        var rec = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        rec.Children.Add(new FontIcon { Glyph = "\uE7C8", FontSize = 14 });
        recordText.Text = "Record";
        rec.Children.Add(recordText);
        record.Content = rec;
        record.Padding = new Thickness(14, 6, 14, 6);
        ToolTipService.SetToolTip(record, "Record your singing with the song (FLAC, in Music › Radiance Music › Karaoke)");
        record.Click += (_, _) => hub?.Engine.SingRecord(record.IsChecked == true);
        Motion.AddPressScale(record);

        foreach (var e in new UIElement[] { keyButton, transpose, tuneButton, reverbButton, guideButton, gainButton, hear, record }) bar.Children.Add(e);
        tune.Toggled += (_, _) => VoiceMoved();
        foreach (var s in new[] { strength, humanize, reverb, gain }) s.ValueChanged += (_, _) => VoiceMoved();
        guide.ValueChanged += (_, e) =>
        {
            if (!setting) hub?.Engine.SingGuideVoice(e.NewValue / 100);
        };
    }

    private static StackPanel Column(params UIElement[] rows)
    {
        var c = new StackPanel { Spacing = 8 };
        foreach (var r in rows) c.Children.Add(r);
        return c;
    }

    /// <summary>A bar button that opens a soft pop-up above it.</summary>
    private static Button Opens(string glyph, TextBlock text, string tip, UIElement content, Flyout flyout)
    {
        var b = PageKit.IconButton(glyph, "", () => { });
        var row = (StackPanel)b.Content;
        row.Children.RemoveAt(1);
        row.Children.Add(text);
        flyout.Content = content;
        flyout.Placement = Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.Top;
        flyout.ShouldConstrainToRootBounds = Program.Dev.Hidden;
        var round = new Style(typeof(FlyoutPresenter));
        round.Setters.Add(new Setter(Control.CornerRadiusProperty, new CornerRadius(16)));
        round.Setters.Add(new Setter(Control.PaddingProperty, new Thickness(20, 16, 20, 18)));
        round.Setters.Add(new Setter(FrameworkElement.MaxWidthProperty, 480.0));
        flyout.FlyoutPresenterStyle = round;
        b.Flyout = flyout;
        ToolTipService.SetToolTip(b, tip);
        return b;
    }

    private void PickKey(int key)
    {
        hub?.Engine.SingPickKey(key);
        keyFlyout.Hide();
    }

    /// <summary>A voice control moved: told once it rests a moment (a drag is many moves).</summary>
    private void VoiceMoved()
    {
        if (setting) return;
        if (!voiceLater.IsRunning) voiceLater.Start();
    }

    private void SendVoice() => hub?.Engine.SingVoice(new SingVoiceView(tune.IsOn, strength.Value / 100, humanize.Value / 100, reverb.Value / 100, gain.Value));

    // ---- open and closed

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        if (hub == null && e.Parameter is EngineHub h)
        {
            hub = h;
            hub.Change += kind =>
            {
                if (!open) return;
                if (kind == ChangeKind.Sing) Render();
                if (kind == ChangeKind.Lyrics) TakeLyrics();
            };
        }
        open = true;
        TakeLyrics();
        hub!.Engine.SingOpen();
        Render();
    }

    protected override void OnNavigatedFrom(NavigationEventArgs e)
    {
        open = false;
        frames.Stop();
        hub?.Engine.SingClose(); // the mic is never on behind another page
    }

    private void TakeLyrics()
    {
        var l = hub!.Engine.Lyrics();
        lines = l.Kind == LyricsKind.Lines ? l.Lines : Array.Empty<LineView>();
        litNow = (uint.MaxValue, 0);
    }

    private void Render()
    {
        var s = hub!.Engine.Sing();
        title.Text = s.Song is { } song ? $"{song.Title} · {song.Byline}" : "Sing";
        var on = s.Stage == SingStageView.Singing;
        Show(singing, on);
        Show(asking, s.Stage == SingStageView.Asking);
        Show(unsplit, s.Stage is SingStageView.Unsplit or SingStageView.Splitting);
        // nothing playing: said here too (the note says it once)
        if (s.Stage == SingStageView.Closed && s.Song == null) title.Text = "Play a song first, then open Sing";
        Show(bar, on);
        Show(score, s.Live);
        var splitting = s.Stage == SingStageView.Splitting;
        splitButton.Visibility = splitting ? Visibility.Collapsed : Visibility.Visible;
        splitRing.Visibility = splitting ? Visibility.Visible : Visibility.Collapsed;
        splitRing.IsActive = splitting;
        splitNote.Text = s.Note;
        splitNote.Visibility = s.Note.Length > 0 ? Visibility.Visible : Visibility.Collapsed;

        banner.Message = s.Banner;
        banner.ActionButton.Visibility = s.OfferMonitor ? Visibility.Visible : Visibility.Collapsed;
        banner.IsOpen = s.Banner.Length > 0;

        keyText.Text = s.KeyText;
        for (var i = 0; i < keys.Count; i++)
        {
            if (i == s.Key) keys[i].Style = (Style)Application.Current.Resources["AccentButtonStyle"];
            else keys[i].ClearValue(StyleProperty);
        }
        transposeText.Text = s.TransposeText;
        lower.IsEnabled = s.CanLower;
        raise.IsEnabled = s.CanRaise;
        hear.IsChecked = s.HearMyself;
        record.IsChecked = s.Recording;
        recordText.Text = s.Recording ? "Recording" : "Record";
        if (!voiceLater.IsRunning)
        {
            setting = true;
            tune.IsOn = s.Voice.TuneOn;
            strength.Value = s.Voice.Strength * 100;
            humanize.Value = s.Voice.Humanize * 100;
            reverb.Value = s.Voice.Reverb * 100;
            gain.Value = s.Voice.GainDb;
            guide.Value = s.GuideVoice * 100;
            setting = false;
        }

        if (s.Card is { } c)
        {
            cardTitle.Text = c.Title;
            cardScore.Text = c.Score.ToString();
            cardLine.Text = c.Line;
            if (!cardAway.IsRunning) cardAway.Start();
        }
        else cardAway.Stop();
        Motion.Fade(card, s.Card != null);

        // (nothing drawn 30 times a second once the song is over)
        if (on && s.Live && !frames.IsRunning) frames.Start();
        else if (!on || !s.Live) frames.Stop();
        if (!s.Live) meter.Value = 0;
        if (on) Frame_();
    }

    private static void Show(UIElement e, bool on) => e.Visibility = on ? Visibility.Visible : Visibility.Collapsed;

    private void Fit(double width, double height)
    {
        var (big, small, tall) = SingLane.Sizes(width, height);
        now.FontSize = big;
        next.FontSize = small;
        laneBox.Height = tall;
        // a phone-narrow window: the sidebar's button is in the corner, and the song's name needs the room
        var narrow = width < 640;
        top.Margin = new Thickness(narrow ? 24 : 0, 0, 0, 0);
        PageKit.SetText(done, narrow ? "Done" : "Done Singing");
        ((StackPanel)mic.Content).Children[1].Visibility = narrow ? Visibility.Collapsed : Visibility.Visible;
    }

    // ---- as it plays

    private void Frame_()
    {
        if (!open || hub == null) return;
        var f = hub.Engine.SingFrame();
        meter.Value = meter.Value * 0.7 + f.Level * 0.3;
        score.Text = $"Score {f.Score}";
        Words(f.At);
        Lane(f);
    }

    /// <summary>The line sung now with its sung words lit, and the next one (text touched only when it changed).</summary>
    private void Words(double at)
    {
        var sung = hub!.Engine.Sung(at);
        if (sung.Length > 0)
        {
            var s = sung[^1];
            if (litNow == (s.Line, s.Chars) || s.Line >= lines.Length) return;
            litNow = (s.Line, s.Chars);
            var all = lines[s.Line].Text;
            // (the engine counts Unicode characters; C# strings count UTF-16)
            var cut = 0;
            for (uint n = 0; n < s.Chars && cut < all.Length; n++) cut += char.IsHighSurrogate(all[cut]) && cut + 1 < all.Length ? 2 : 1;
            lit.Text = all[..cut];
            rest.Text = all[cut..];
            next.Text = s.Line + 1 < lines.Length ? lines[s.Line + 1].Text : "";
            return;
        }
        litNow = (uint.MaxValue, 0);
        var coming = lines.FirstOrDefault(l => l.Start > at)?.Text ?? "";
        var mark = lines.Length == 0 ? "♪" : "";
        if (lit.Text != "") lit.Text = "";
        if (rest.Text != mark) rest.Text = mark;
        if (next.Text != coming) next.Text = coming;
    }

    private void Lane(SingFrameView f)
    {
        if (lane.ActualWidth <= 0) return;
        var l = SingLane.Of(f.At, f.Low, f.High, lane.ActualWidth, lane.ActualHeight, calm: !Motion.Enabled);
        while (bars.Count < f.Notes.Length)
        {
            var b = new Rectangle { Height = 12, RadiusX = 6, RadiusY = 6, Fill = Brush("ControlStrongFillColorDefaultBrush"), Opacity = 0.5 };
            bars.Add(b);
            lane.Children.Insert(0, b);
        }
        for (var i = 0; i < bars.Count; i++)
        {
            if (i >= f.Notes.Length)
            {
                bars[i].Visibility = Visibility.Collapsed;
                continue;
            }
            var n = f.Notes[i];
            bars[i].Visibility = Visibility.Visible;
            bars[i].Width = Math.Max(4, l.X(n.End) - l.X(n.Start));
            Canvas.SetLeft(bars[i], l.X(n.Start));
            Canvas.SetTop(bars[i], l.Y(n.Midi) - 6);
        }
        var shape = new PathGeometry();
        PolyLineSegment? run = null;
        foreach (var p in f.Line)
        {
            if (p.Silent || !l.Shows(p.At))
            {
                run = null;
                continue;
            }
            var at = new Windows.Foundation.Point(l.X(p.At), l.Y(p.Midi));
            if (run == null)
            {
                run = new PolyLineSegment();
                shape.Figures.Add(new PathFigure { StartPoint = at, IsFilled = false, Segments = { run } });
            }
            run.Points.Add(at);
        }
        voice.Data = shape;
        moment.Height = Math.Max(0, lane.ActualHeight - 16);
        Canvas.SetLeft(moment, l.X(f.At) - 1);
        Canvas.SetTop(moment, 8);
    }

    // ---- the screenshots' --act sing:…

    internal bool Act(string what)
    {
        switch (what)
        {
            case "key": keyFlyout.ShowAt(keyButton); return true;
            case "tune": tuneFlyout.ShowAt(tuneButton); return true;
            case "mic": _ = Dialogs.MicrophoneDialog.Show(hub!, XamlRoot); return true;
            case "up": hub?.Engine.SingTranspose(1); return true;
            case "record": hub?.Engine.SingRecord(record.IsChecked != true); return true;
            case "split": hub?.Engine.SingSplit(); return true;
            case "headphones": hub?.Engine.SingListenOn(true); return true;
            case "log":
                var s = hub!.Engine.Sing();
                var f = hub.Engine.SingFrame();
                Crash.Note($"sing: {s.Stage} '{s.Song?.Title}' {s.KeyText}, {s.TransposeText}, banner '{s.Banner}', recording {s.Recording}, at {f.At:0.0}, level {f.Level:0.00}, score {f.Score}, {f.Notes.Length} notes, {f.Line.Count(p => !p.Silent)} of {f.Line.Length} pitches, {lines.Length} lines, delay '{hub.Engine.MicDelay()}'");
                return true;
            default: return false;
        }
    }
}
