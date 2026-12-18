using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Animation;
using RadianceMusic.Native;

namespace RadianceMusic.Controls;

/// <summary>
/// The player bar, as the GTK app's (ui.rs layout): the song (cover, title, names) at the start;
/// Shuffle, Previous, Play, Next, Repeat with the times and the seek bar in the middle; mute and the
/// volume at the end, with the heart, Lyrics and Queue. Where the end can't hold it all the volume
/// slider shrinks, then goes (BarFit: the heart stays); under 600 the bar keeps only the song and
/// Previous/Play/Next. A click on the song opens Now Playing (#54); the quality pill says "Loading…" until a
/// song plays (#55), and where there's no room for it, the names' line says it instead.
/// </summary>
internal sealed class PlayerBar : Grid
{
    private const double Phone = 600;
    private readonly EngineHub hub;
    private readonly SeekModel seek = new();
    private readonly Border art = new() { Width = 56, Height = 56, CornerRadius = new CornerRadius(8) };
    private readonly TextBlock title = new() { Text = "Nothing playing", Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"], TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.NoWrap };
    private readonly TextBlock byline = new() { Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"], Foreground = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"], TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.NoWrap };
    private readonly Button shuffle, previous, play, next, repeat, mute, heart;
    private readonly FontIcon heartIcon = new() { Glyph = "\uEB51", FontSize = 15 };
    private readonly FontIcon playIcon = new() { Glyph = "\uE768", FontSize = 18 };
    /// <summary>Spins round the Play button while the song loads (owner, 2026-11-08: "yung play pause button paikotin mo
    /// pag loading"), as the phone's: a soft ring, gone the moment it plays.
    /// The ring is drawn here (a rounded arc turning once a second), not WinUI's ProgressRing: that one's animated player
    /// didn't draw in the VM's check (2026-11-08), so its arc may not show where it matters.</summary>
    private readonly Microsoft.UI.Xaml.Shapes.Path playRing = LoadingArc(50);
    private readonly Storyboard playSpin;
    private bool spinning;
    private readonly FontIcon repeatIcon = new() { Glyph = "\uE8EE", FontSize = 15 };
    private readonly FontIcon muteIcon = new() { Glyph = "\uE767", FontSize = 15 };
    private readonly Slider bar = new() { Minimum = 0, Maximum = 1, StepFrequency = 0.1, IsThumbToolTipEnabled = false, VerticalAlignment = VerticalAlignment.Center };
    private readonly Slider volume = new() { Minimum = 0, Maximum = 100, Width = 120, IsThumbToolTipEnabled = false, VerticalAlignment = VerticalAlignment.Center };
    private readonly TextBlock at = new() { Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"], Foreground = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"], VerticalAlignment = VerticalAlignment.Center, MinWidth = 36, TextAlignment = TextAlignment.Right };
    private readonly TextBlock length = new() { Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"], Foreground = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"], VerticalAlignment = VerticalAlignment.Center, MinWidth = 36 };
    private readonly StackPanel songWords;
    private readonly Border qualityPill = new() { CornerRadius = new CornerRadius(12), Padding = new Thickness(8, 2, 8, 2), VerticalAlignment = VerticalAlignment.Center, MaxWidth = BarFit.Pill, Visibility = Visibility.Collapsed };
    private readonly TextBlock qualityText = new() { Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"], TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.NoWrap };
    private bool pillRoom;
    private readonly Button mixerButton, singButton;
    private readonly Flyout mixerPopup;
    private bool setting;
    private string artFor = "";

    public PlayerBar(EngineHub hub)
    {
        this.hub = hub;
        Padding = new Thickness(16, 8, 16, 10);
        ColumnSpacing = 16;
        // as Media Player's bar: a layer over the window's Mica, a hairline above it
        Background = (Brush)Application.Current.Resources["LayerFillColorDefaultBrush"];
        BorderBrush = (Brush)Application.Current.Resources["CardStrokeColorDefaultBrush"];
        BorderThickness = new Thickness(0, 1, 0, 0);
        ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star), MinWidth = 160 });
        ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(2, GridUnitType.Star), MaxWidth = 640 });
        ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

        // the song
        art.Background = (Brush)Application.Current.Resources["CardBackgroundFillColorDefaultBrush"];
        songWords = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        songWords.Children.Add(title);
        songWords.Children.Add(byline);
        var start = new Grid { ColumnSpacing = 12 };
        start.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        start.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        start.Children.Add(art);
        SetColumn(songWords, 1);
        start.Children.Add(songWords);
        // the song opens Now Playing, as the Linux bar's (a button: the keyboard and Narrator reach it too)
        var open = new Button
        {
            Content = start,
            Padding = new Thickness(4),
            Margin = new Thickness(-4),
            BorderThickness = new Thickness(0),
            Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Center,
        };
        ToolTipService.SetToolTip(open, "Open Now Playing");
        AutomationProperties.SetName(open, "Open Now Playing");
        open.Click += (_, _) =>
        {
            if (hub.Engine.Now().Song != null) App.Window?.Show("playing");
        };
        Children.Add(open);

        // the controls and the seek bar
        shuffle = Round(new FontIcon { Glyph = "\uE8B1", FontSize = 15 }, "Shuffle", () => hub.Engine.SetShuffle(!hub.Engine.Now().Shuffle));
        previous = Round(new FontIcon { Glyph = "\uE892", FontSize = 15 }, "Previous", () => hub.Engine.Skip(-1));
        play = Round(playIcon, "Play", () => hub.Engine.TogglePlay(), accent: true);
        next = Round(new FontIcon { Glyph = "\uE893", FontSize = 15 }, "Next", () => hub.Engine.Skip(1));
        repeat = Round(repeatIcon, "Repeat: off", () => hub.Engine.CycleRepeat());
        var controls = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, HorizontalAlignment = HorizontalAlignment.Center };
        var playSlot = new Grid { Width = 50, Height = 50, VerticalAlignment = VerticalAlignment.Center };
        play.HorizontalAlignment = HorizontalAlignment.Center;
        play.VerticalAlignment = VerticalAlignment.Center;
        playSlot.Children.Add(play);
        playSlot.Children.Add(playRing);
        playSpin = Spin(playRing);
        foreach (var b in new FrameworkElement[] { shuffle, previous, playSlot, next, repeat }) controls.Children.Add(b);
        var timeline = new Grid { ColumnSpacing = 8 };
        timeline.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        timeline.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        timeline.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        timeline.Children.Add(at);
        SetColumn(bar, 1);
        timeline.Children.Add(bar);
        SetColumn(length, 2);
        timeline.Children.Add(length);
        var middle = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
        middle.Children.Add(controls);
        middle.Children.Add(timeline);
        SetColumn(middle, 1);
        Children.Add(middle);
        bar.AddHandler(PointerPressedEvent, new PointerEventHandler((_, _) => seek.BeginDrag()), true);
        bar.AddHandler(PointerReleasedEvent, new PointerEventHandler((_, _) => hub.Engine.Seek(seek.EndDrag(bar.Value))), true);
        bar.AddHandler(PointerCaptureLostEvent, new PointerEventHandler((_, _) => hub.Engine.Seek(seek.EndDrag(bar.Value))), true);
        bar.ValueChanged += (_, e) =>
        {
            if (setting) return;
            seek.Drag(e.NewValue);
            at.Text = SeekModel.Clock(e.NewValue);
        };

        // the heart and the volume
        heart = Round(heartIcon, "Like: saves the song", () =>
        {
            if (hub.Engine.Now().Song is { } s) hub.Engine.ToggleLike(s.Key);
        });
        mute = Round(muteIcon, "Mute", ToggleMute);
        // the Mixer: a soft, rounded pop-up above the bar (owner, 2026-11-06), the sliders heard at once
        var mixer = new Mixer(hub);
        mixerPopup = new Flyout { Content = mixer, Placement = Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.Top, ShouldConstrainToRootBounds = Program.Dev.Hidden };
        var round = new Style(typeof(FlyoutPresenter));
        round.Setters.Add(new Setter(Control.CornerRadiusProperty, new CornerRadius(16)));
        round.Setters.Add(new Setter(Control.BorderThicknessProperty, new Thickness(0)));
        round.Setters.Add(new Setter(Control.PaddingProperty, new Thickness(20, 16, 20, 18)));
        round.Setters.Add(new Setter(FrameworkElement.MaxWidthProperty, 480.0));
        mixerPopup.FlyoutPresenterStyle = round;
        mixerPopup.Opened += (_, _) => mixer.Shown(true);
        mixerPopup.Closed += (_, _) => mixer.Shown(false);
        mixerButton = Round(new FontIcon { Glyph = "\uE9E9", FontSize = 15 }, "Mixer: the song's parts, No vocals, Low cut, High cut, Reverb", () => mixerPopup.ShowAt(mixerButton));
        singButton = Round(new FontIcon { Glyph = "\uE720", FontSize = 15 }, "Sing: karaoke with your own mic", () => App.Window?.Show("sing"));
        var lyricsButton = Round(new FontIcon { Glyph = "\uE8D2", FontSize = 15 }, "Lyrics", () => App.Window?.ToggleSide("lyrics"));
        var queueButton = Round(new FontIcon { Glyph = "\uE8FD", FontSize = 15 }, "Queue: what plays next", () => App.Window?.ToggleSide("queue"));
        var end = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
        qualityPill.Background = (Brush)Application.Current.Resources["ControlFillColorSecondaryBrush"];
        qualityPill.Child = qualityText;
        end.Children.Add(heart);
        end.Children.Add(mute);
        end.Children.Add(volume);
        end.Children.Add(qualityPill);
        end.Children.Add(mixerButton);
        end.Children.Add(singButton);
        end.Children.Add(lyricsButton);
        end.Children.Add(queueButton);
        SetColumn(end, 2);
        Children.Add(end);
        volume.ValueChanged += (_, e) =>
        {
            if (setting) return;
            hub.Engine.SetVolume(e.NewValue / 100);
        };

        SizeChanged += (_, e) => Fit(e.NewSize.Width);
        hub.Change += kind =>
        {
            if (kind is ChangeKind.Now or ChangeKind.Party) Render();
            else if (kind == ChangeKind.Position) Position();
        };
        Render();
    }

    /// <summary>The Mixer's pop-up opened (the screenshots' --act mixer-open).</summary>
    internal bool OpenMixer()
    {
        if (!mixerButton.IsEnabled) return false;
        mixerPopup.ShowAt(mixerButton);
        return true;
    }

    /// <summary>A rounded arc a little over a quarter of a circle, round [side], in the accent colour, hidden until a song
    /// loads.</summary>
    private static Microsoft.UI.Xaml.Shapes.Path LoadingArc(double side)
    {
        const double thick = 3;
        var r = (side - thick) / 2;
        var c = side / 2;
        double At(double degrees, Func<double, double> f) => f(degrees * Math.PI / 180);
        var figure = new PathFigure { StartPoint = new Windows.Foundation.Point(c, c - r), IsClosed = false, IsFilled = false };
        figure.Segments.Add(new ArcSegment
        {
            Point = new Windows.Foundation.Point(c + r * At(10, Math.Cos), c + r * At(10, Math.Sin)),
            Size = new Windows.Foundation.Size(r, r),
            SweepDirection = SweepDirection.Clockwise,
            IsLargeArc = false,
        });
        var geometry = new PathGeometry();
        geometry.Figures.Add(figure);
        return new Microsoft.UI.Xaml.Shapes.Path
        {
            Data = geometry,
            Width = side,
            Height = side,
            Stroke = (Brush)Application.Current.Resources["AccentFillColorDefaultBrush"],
            StrokeThickness = thick,
            StrokeStartLineCap = PenLineCap.Round,
            StrokeEndLineCap = PenLineCap.Round,
            IsHitTestVisible = false,
            Visibility = Visibility.Collapsed,
            RenderTransform = new RotateTransform { CenterX = c, CenterY = c },
        };
    }

    /// <summary>Turns [arc] once a second, for as long as it runs.</summary>
    private static Storyboard Spin(UIElement arc)
    {
        var turn = new DoubleAnimation { From = 0, To = 360, Duration = new Duration(TimeSpan.FromSeconds(1)), RepeatBehavior = RepeatBehavior.Forever };
        Storyboard.SetTarget(turn, arc.RenderTransform);
        Storyboard.SetTargetProperty(turn, "Angle");
        var board = new Storyboard();
        board.Children.Add(turn);
        return board;
    }

    /// <summary>The ring round Play shown and turning while the song loads, gone once it plays (only on a change).</summary>
    private void ShowLoading(bool loading)
    {
        if (loading == spinning) return;
        spinning = loading;
        playRing.Visibility = loading ? Visibility.Visible : Visibility.Collapsed;
        if (loading) playSpin.Begin();
        else playSpin.Stop();
        AutomationProperties.SetHelpText(play, loading ? "Loading the song" : "");
        if (Program.Dev.Shot != null) Crash.Note(loading ? "bar: the ring round Play turns (loading)" : "bar: the ring round Play stops");
    }

    private static Button Round(FontIcon icon, string tip, Action click, bool accent = false)
    {
        var b = new Button
        {
            Content = icon,
            Width = accent ? 44 : 36,
            Height = accent ? 44 : 36,
            Padding = new Thickness(0),
            CornerRadius = new CornerRadius(999),
            BorderThickness = new Thickness(0),
        };
        if (accent) b.Style = (Style)Application.Current.Resources["AccentButtonStyle"];
        else b.Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent);
        ToolTipService.SetToolTip(b, tip);
        b.Click += (_, _) => click();
        return b;
    }

    private void Fit(double width)
    {
        var slider = BarFit.Volume(width - Padding.Left - Padding.Right - 2 * ColumnSpacing);
        volume.Width = Math.Max(slider, BarFit.MinSlider);
        volume.Visibility = slider > 0 ? Visibility.Visible : Visibility.Collapsed;
        var phone = width < Phone ? Visibility.Collapsed : Visibility.Visible;
        foreach (var e in new UIElement[] { shuffle, repeat, mute, byline, at, length }) e.Visibility = phone;
        var inner = width - Padding.Left - Padding.Right - 2 * ColumnSpacing;
        singButton.Visibility = BarFit.Sing(inner) ? Visibility.Visible : Visibility.Collapsed;
        pillRoom = BarFit.Quality(inner);
        if (pillRoom) qualityPill.MaxWidth = BarFit.PillWidth(inner);
        ShowQuality();
    }

    /// <summary>What's playing, or "Loading…" (the engine's words): in the pill where there's room, else
    /// "Loading…" on the names' line while the song starts (the byline is back once it plays).</summary>
    private void ShowQuality()
    {
        var now = hub.Engine.Now();
        var song = now.Song;
        qualityText.Text = now.Quality;
        ToolTipService.SetToolTip(qualityPill, now.Quality.Length > 0 ? now.Quality : null);
        qualityPill.Visibility = pillRoom && song != null && now.Quality.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        byline.Text = now.Loading && !pillRoom ? now.Quality : song?.Byline ?? "";
    }

    /// <summary>Mute or not (the engine's: the volume kept as it was, never louder on unmute).</summary>
    private void ToggleMute() => hub.Engine.SetMuted(!hub.Engine.Now().Muted);

    private void Render()
    {
        var now = hub.Engine.Now();
        var song = now.Song;
        title.Text = song?.Title ?? "Nothing playing";
        ShowQuality();
        foreach (var c in new Control[] { play, previous, bar, heart, mixerButton, singButton }) c.IsEnabled = song != null;
        heartIcon.Glyph = now.Liked ? "\uEB52" : "\uEB51";
        heartIcon.Foreground = now.Liked ? (Brush)Application.Current.Resources["SystemFillColorCriticalBrush"] : (Brush)Application.Current.Resources["TextFillColorPrimaryBrush"];
        ToolTipService.SetToolTip(heart, now.Liked ? "Liked. Click to remove from Liked" : "Like: saves the song");
        previous.IsEnabled = now.CanPrevious;
        next.IsEnabled = now.CanNext;
        playIcon.Glyph = now.Playing ? "\uE769" : "\uE768";
        ShowLoading(now.Loading && song != null);
        // in a listening party: Play/Pause is the party's (when you control it) or hearing it here (stage 4c-2)
        var party = hub.Engine.Party();
        ToolTipService.SetToolTip(play, party.Server.Length > 0 ? party.BarTip : now.Playing ? "Pause" : "Play");
        ToolTipService.SetToolTip(shuffle, now.Shuffle ? "Shuffle: on" : "Shuffle");
        Tint(shuffle, now.Shuffle);
        var (glyph, tip) = now.Repeat switch
        {
            RepeatMode.All => ("\uE8EE", "Repeat: the whole queue"),
            RepeatMode.One => ("\uE8ED", "Repeat: this song"),
            _ => ("\uE8EE", "Repeat: off"),
        };
        repeatIcon.Glyph = glyph;
        ToolTipService.SetToolTip(repeat, tip);
        repeat.Opacity = now.Repeat == RepeatMode.Off ? 0.55 : 1;
        Tint(repeat, now.Repeat != RepeatMode.Off);
        muteIcon.Glyph = now.Muted || now.Volume <= 0 ? "\uE74F" : now.Volume < 0.34 ? "\uE993" : now.Volume < 0.67 ? "\uE994" : "\uE767";
        ToolTipService.SetToolTip(mute, now.Muted ? "Unmute" : "Mute");
        setting = true;
        volume.Value = now.Volume * 100;
        bar.Maximum = Math.Max(1, now.Length);
        setting = false;
        length.Text = SeekModel.Clock(now.Length);
        Position();
        var source = song?.Art ?? "";
        if (source != artFor)
        {
            artFor = source;
            _ = LoadArt(source);
        }
    }

    /// <summary>On: the accent colour (Shuffle on, Repeat on); off: the button's own colour again.</summary>
    private static void Tint(Button b, bool on)
    {
        if (on) b.Foreground = (Brush)Application.Current.Resources["AccentTextFillColorPrimaryBrush"];
        else b.ClearValue(Control.ForegroundProperty);
    }

    private void Position()
    {
        var now = hub.Engine.Now();
        seek.Position(now.At);
        setting = true;
        bar.Maximum = Math.Max(1, now.Length);
        bar.Value = Math.Min(seek.Shown, bar.Maximum);
        setting = false;
        at.Text = SeekModel.Clock(seek.Shown);
    }

    private async Task LoadArt(string source)
    {
        var image = await ArtCache.LoadAsync(hub.Engine, source, 112);
        if (source != artFor) return;
        art.Background = image != null ? new ImageBrush { ImageSource = image, Stretch = Stretch.UniformToFill } : (Brush)Application.Current.Resources["CardBackgroundFillColorDefaultBrush"];
    }
}
