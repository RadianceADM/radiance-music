using RadianceMusic;
using Xunit;

namespace RadianceMusic.Tests;

/// <summary>A delay the test fires by hand.</summary>
internal sealed class HandDelay : IDelay
{
    private Action? pending;
    public int Starts { get; private set; }
    public void Restart(TimeSpan wait, Action then) { pending = then; Starts++; }
    public void Fire() { var p = pending; pending = null; p?.Invoke(); }
}

public class DebounceTests
{
    [Fact]
    public void pokes_within_300ms_run_once_with_the_last_text()
    {
        var delay = new HandDelay();
        var ran = new List<string>();
        var d = new Debounce(TimeSpan.FromMilliseconds(300), ran.Add, delay);
        d.Poke("b");
        d.Poke("bi");
        d.Poke("binhi");
        Assert.Equal(3, delay.Starts);
        Assert.Equal(TimeSpan.FromMilliseconds(300), Debounce.SearchWait);
        delay.Fire();
        delay.Fire();
        Assert.Equal(new[] { "binhi" }, ran);
    }
}

public class LyricScrollTests
{
    [Fact]
    public void scrolls_only_when_the_first_lit_line_changes()
    {
        var f = new LyricFollower();
        Assert.Equal(0, f.Next(new uint[] { 0 }));
        Assert.Null(f.Next(new uint[] { 0 }));
        Assert.Null(f.Next(new uint[] { 0, 1 }));
        Assert.Equal(1, f.Next(new uint[] { 1 }));
        Assert.Null(f.Next(Array.Empty<uint>()));
        f.Reset();
        Assert.Equal(1, f.Next(new uint[] { 1 }));
    }
}

public class SeekTests
{
    [Fact]
    public void position_updates_dont_move_a_dragged_slider()
    {
        var s = new SeekModel();
        s.Position(10);
        Assert.Equal(10, s.Shown);
        s.BeginDrag();
        s.Drag(20);
        s.Position(30);
        Assert.Equal(20, s.Shown);
        Assert.Equal(42, s.EndDrag(42));
        s.Position(42.2);
        Assert.Equal(42.2, s.Shown);
        Assert.Equal("4:05", SeekModel.Clock(245.3));
        Assert.Equal("0:00", SeekModel.Clock(-3));
        Assert.Equal("61:01", SeekModel.Clock(3661));
    }
}

public class TrayTextTests
{
    [Fact]
    public void cuts_at_127_utf16_units()
    {
        var t = TrayText.Tooltip(new string('a', 200), "Someone");
        Assert.True(t.Length <= 127);
        // a title of emoji (surrogate pairs) never ends in half of one
        var emoji = string.Concat(Enumerable.Repeat("\U0001F3B5", 100));
        var cut = TrayText.Tooltip(emoji, "");
        Assert.True(cut.Length <= 127);
        Assert.False(char.IsHighSurrogate(cut[^1]));
    }

    [Fact]
    public void joins_title_and_byline()
    {
        Assert.Equal("Binhi – Arthur Nery", TrayText.Tooltip("Binhi", "Arthur Nery"));
        Assert.Equal("Binhi", TrayText.Tooltip("Binhi", ""));
        Assert.Equal("Radiance Music", TrayText.Tooltip("", ""));
    }
}

public class AzLightTests
{
    [Fact]
    public void TheLastLetterAtTheTopLights()
    {
        Assert.Equal(2, AzLight.Pick(new double[] { -300, -10, 30, 400 }));
    }

    [Fact]
    public void NoneAtTheTopLightsTheFirst()
    {
        Assert.Equal(0, AzLight.Pick(new double[] { 120, 400 }));
        Assert.Null(AzLight.Pick(Array.Empty<double>()));
    }
}

public class QueueDropTests
{
    [Fact]
    public void ARowMovedDownGoesBeforeTheOneAfterItsNewPlace()
    {
        // the song playing at 4: the list shows 5, 6, 7, …
        Assert.Equal(((uint)5, (uint)8), QueueDrop.Map(5, 0, 2));
    }

    [Fact]
    public void ARowMovedUpGoesBeforeItsNewPlace()
    {
        Assert.Equal(((uint)8, (uint)6), QueueDrop.Map(5, 3, 1));
        Assert.Null(QueueDrop.Map(5, 1, 1));
    }
}

public class LyricClockTests
{
    [Fact]
    public void ItCountsOnWhilePlaying()
    {
        Assert.Equal(12.4, LyricClock.At(12.0, 1000, 1400, true), 6);
        Assert.Equal(12.0, LyricClock.At(12.0, 1000, 1400, false));
        Assert.Equal(13.0, LyricClock.At(12.0, 1000, 4000, true), 6);
    }
}

public class LensScaleTests
{
    [Fact]
    public void TheMiddleIsWholeAndTheEdgesSmaller()
    {
        Assert.Equal(1.0, LensScale.Scale(0), 6);
        Assert.Equal(0.58, LensScale.Scale(-1), 6);
        Assert.Equal(0.7, LensScale.Scale(1), 6);
        Assert.Equal(0.7, LensScale.Scale(3), 6);
        Assert.Contains("0.58", LensScale.Expression);
        Assert.Contains("0.7", LensScale.Expression);
    }
}

/// <summary>The side panel's Lyrics tab only where Now Playing doesn't show the lyrics itself (the GTK app's sync_lyrics_tab).</summary>
public class SideTabsTests
{
    [Fact]
    public void NowPlayingWithItsLyricsColumnLeavesThePanelNoLyricsTab()
    {
        Assert.False(SideTabs.HasLyrics(onNowPlaying: true, pageShowsLyrics: true));
        Assert.True(SideTabs.HasLyrics(onNowPlaying: true, pageShowsLyrics: false)); // a narrow window: no column, the tab stays
        Assert.True(SideTabs.HasLyrics(onNowPlaying: false, pageShowsLyrics: false));
    }

    [Fact]
    public void APanelOnLyricsGoesToTheQueueWhenTheTabGoes()
    {
        Assert.Equal("queue", SideTabs.Tab("lyrics", hasLyrics: false));
        Assert.Equal("lyrics", SideTabs.Tab("lyrics", hasLyrics: true));
        Assert.Equal("queue", SideTabs.Tab("queue", hasLyrics: false));
    }
}

/// <summary>The player bar's end (heart, mute, volume, Lyrics, Queue): the volume slider shrinks, then goes, so the heart stays.</summary>
public class BarFitTests
{
    // the bar's inner width: the window's less its padding (32) and column gaps (32)
    [Fact]
    public void AWideBarKeepsTheWholeSlider() => Assert.Equal(120, BarFit.Volume(1336)); // a 1400 px window

    // (five buttons since the Mixer's pop-up joined the bar: heart, mute, Mixer, Lyrics, Queue)
    [Fact]
    public void AMidSizeBarShrinksItSoTheHeartStays()
    {
        var slider = BarFit.Volume(1136); // a 1200 px window: its end column is 284 px
        Assert.InRange(slider, BarFit.MinSlider, 119);
        Assert.True(BarFit.EndWithoutSlider + slider <= BarFit.Side(1136));
    }

    [Fact]
    public void ANarrowBarLetsItGo()
    {
        Assert.Equal(0, BarFit.Volume(936)); // a 1000 px window: the slider goes, mute stays
        Assert.Equal(0, BarFit.Volume(796));
        Assert.Equal(5 * 36 + 5 * 6, BarFit.EndWithoutSlider);
    }

    // the quality pill ("Loading…", then what's playing, as the Linux bar's): only where the whole slider fits beside it
    [Fact]
    public void AMaximizedBarHasRoomForTheQuality() => Assert.True(BarFit.Quality(1856)); // a 1920 px window

    [Fact]
    public void A1400BarKeepsTheSliderInstead() => Assert.False(BarFit.Quality(1336));

    // Sing's button (#1758) never takes the slider's, the heart's or the quality's room
    [Fact]
    public void SingComesWhereTheWholeSliderStaysToo()
    {
        Assert.False(BarFit.Sing(1336));
        Assert.True(BarFit.Sing(1856));
        for (var inner = 400.0; inner < 3000; inner += 10)
        {
            if (!BarFit.Sing(inner)) continue;
            Assert.Equal(120, BarFit.Volume(inner));
            var pill = BarFit.Quality(inner) ? BarFit.PillWidth(inner) + BarFit.PillGap : 0;
            Assert.True(BarFit.EndWithoutSlider + BarFit.SingButton + BarFit.Slider + pill <= BarFit.Side(inner));
            if (BarFit.Quality(inner)) Assert.InRange(BarFit.PillWidth(inner), 150, 200);
        }
    }
}

/// <summary>Sing's pitch lane (#1758).</summary>
public class SingLaneTests
{
    [Fact]
    public void NowIsThreeSecondsIn()
    {
        var l = SingLane.Of(20, 60, 72, 700, 120, calm: false);
        Assert.Equal(300, l.X(20), 6);
        Assert.Equal(120, l.Y(60), 6);
        Assert.Equal(0, l.Y(72), 6);
        Assert.True(l.Shows(17) && l.Shows(24) && !l.Shows(16.9));
    }

    [Fact]
    public void WithAnimationsOffItTurnsAPage()
    {
        Assert.Equal(14, SingLane.Of(15, 60, 72, 700, 120, calm: true).From);
        Assert.Equal(14, SingLane.Of(20.9, 60, 72, 700, 120, calm: true).From);
        Assert.Equal(21, SingLane.Of(21, 60, 72, 700, 120, calm: true).From);
    }

    [Fact]
    public void ASmallWindowHasSmallerWords()
    {
        Assert.True(SingLane.Sizes(460, 600).Now < SingLane.Sizes(1000, 700).Now);
        Assert.True(SingLane.Sizes(1000, 700).Now < SingLane.Sizes(1800, 900).Now);
    }
}

/// <summary>Now Playing's art: the square cover, or a video wider (16:9, as the GTK app's) within the room it has.</summary>
public class ArtFitTests
{
    [Fact]
    public void ACoverStaysSquare() => Assert.Equal((340.0, 340.0), ArtFit.Of(340, 900, video: false));

    [Fact]
    public void AVideoIsWiderAsFarAsTheRoomGoes()
    {
        var (w, h) = ArtFit.Of(340, 2000, video: true);
        Assert.Equal(340 * 16 / 9.0, w, 3);
        Assert.Equal(340, h, 3);
        Assert.Equal((500.0, 281.25), ArtFit.Of(340, 500, video: true));
    }

    [Fact]
    public void AVideoNeverGetsNarrowerThanTheCover() => Assert.Equal((340.0, 191.25), ArtFit.Of(340, 200, video: true));
}

/// <summary>Once a second, as the GTK app's check_lyrics_shown: the line lit now, out of sight
/// twice, is brought back; with nothing lit (a break, the outro) the column is left alone (review I4).</summary>
public class LeadCheckTests
{
    [Fact]
    public void NothingLitNeverScrolls() => Assert.Equal((0, false), LeadCheck.Step(lit: null, inSight: false, misses: 1));

    [Fact]
    public void ALitLineOutOfSightTwiceComesBack()
    {
        Assert.Equal((1, false), LeadCheck.Step(lit: 3, inSight: false, misses: 0));
        Assert.Equal((0, true), LeadCheck.Step(lit: 3, inSight: false, misses: 1));
    }

    [Fact]
    public void InSightStartsTheCountAgain() => Assert.Equal((0, false), LeadCheck.Step(lit: 3, inSight: true, misses: 1));
}

/// <summary>The start's sunrise (the Linux app's splash.rs and its numbers, #55): the sun holds at least 1.4 s,
/// settles once the app is ready (or after 10 s), the logo writes itself, the app shows, then the dark opens.</summary>
public class SplashTimelineTests
{
    private static SplashTimeline At(SplashTimeline line, params double[] frames)
    {
        foreach (var t in frames) line.Frame(t);
        return line;
    }

    [Fact]
    public void TheSunHoldsUntilItHasShownEvenWhenReady()
    {
        var line = new SplashTimeline();
        line.SetReady();
        At(line, 0, 0.5, 1.0);
        Assert.Null(line.SettleFrom);
        At(line, 1.4);
        Assert.Equal(1.4, line.SettleFrom);
    }

    [Fact]
    public void ItSettlesAfterTenSecondsReadyOrNot()
    {
        var line = At(new SplashTimeline(), 0, 5, 9.9);
        Assert.Null(line.SettleFrom);
        At(line, 10);
        Assert.Equal(10, line.SettleFrom);
    }

    [Fact]
    public void TheAppShowsOnceTheLogoIsWrittenThenTheDarkOpens()
    {
        var line = new SplashTimeline();
        line.SetReady();
        At(line, 0, 1.4, 3.7);
        Assert.False(line.ContentShown);
        At(line, 3.8); // 1.4 + 0.35 + 0.3 + 1.75: written
        Assert.True(line.ContentShown);
        At(line, 4.0, 4.1);
        Assert.Null(line.FadeFrom); // it stays a moment (0.35 s)
        At(line, 4.2);
        Assert.Equal(4.2, line.FadeFrom);
        Assert.False(line.Done);
        At(line, 5.2); // 0.9 s later: the app alone
        Assert.True(line.Done);
    }

    [Fact]
    public void AClickGoesStraightInOnlyOnceReady()
    {
        var line = At(new SplashTimeline(), 0, 0.5);
        line.Skip();
        Assert.Null(line.FadeFrom);
        line.SetReady();
        At(line, 0.6);
        line.Skip();
        Assert.Equal(0.6, line.FadeFrom);
        Assert.True(line.ContentShown);
    }

    [Fact]
    public void TheLogoWritesItselfStrokeByStroke()
    {
        var line = new SplashTimeline();
        line.SetReady();
        At(line, 0, 1.4);
        At(line, 1.4 + 0.35 + 0.3 + 0.65); // the R written, the leg just begun, no tail yet
        var (r, leg, tail) = line.Strokes;
        Assert.Equal(1, r, 3);
        Assert.InRange(leg, 0.001, 0.2);
        Assert.Equal(0, tail);
        Assert.Equal(0, line.Name);
        At(line, 1.4 + 0.35 + 0.3 + 1.7); // all of it, and the name under it
        Assert.Equal((1.0, 1.0, 1.0), line.Strokes);
        Assert.Equal(1, line.Name, 3);
    }

    [Fact]
    public void TheSunRisesAndItsBarsPlayUntilTheySettle()
    {
        var line = At(new SplashTimeline(), 0.5);
        Assert.InRange(line.Rise, 0.4, 0.6);
        Assert.Equal(0, line.Play);
        At(line, 1.2);
        Assert.Equal(1, line.Play, 3);
        line.SetReady();
        At(line, 1.4, 1.4 + 0.35);
        Assert.Equal(0, line.Play, 3); // at rest
    }

    /// <summary>Getting splitting ready at the first start (stage 3, splash.rs hold): the sun keeps playing,
    /// past the 10 s too, until it's let go; then, ready, it settles at the next frame.</summary>
    [Fact]
    public void AHeldSunNeverSettles()
    {
        var line = new SplashTimeline();
        line.Hold();
        line.SetReady();
        At(line, 0, 1.4, 10, 30);
        Assert.Null(line.SettleFrom);
        Assert.Equal(1, line.Play, 3); // still playing
        line.Release();
        At(line, 30.02);
        Assert.Equal(30.02, line.SettleFrom);
    }

    [Fact]
    public void AClickWhileHeldWaits()
    {
        var line = new SplashTimeline();
        line.Hold();
        line.SetReady();
        At(line, 0, 2);
        line.Skip();
        Assert.Null(line.FadeFrom);
        Assert.False(line.ContentShown);
        line.Release();
        line.Skip();
        Assert.Equal(2, line.FadeFrom);
    }
}

/// <summary>The Mixer's effects as the Linux app shows them (ui.rs fx_values / fx_tooltips): each slider off
/// at its left, Low cut and High cut on a log scale in Hz, Reverb in %.</summary>
public class EffectTextTests
{
    [Fact]
    public void TheSlidersRunTheLinuxAppsRanges()
    {
        Assert.Equal(20, EffectText.LowCut(0));
        Assert.Equal(500, EffectText.LowCut(1));
        Assert.Equal(20000, EffectText.HighCut(0));
        Assert.Equal(1500, EffectText.HighCut(1));
        Assert.Equal(42, EffectText.Reverb(0.42));
        Assert.Equal(0.5, EffectText.LowPos(EffectText.LowCut(0.5)), 2);
        Assert.Equal(0.25, EffectText.HighPos(EffectText.HighCut(0.25)), 2);
    }

    [Fact]
    public void HertzAsTheLinuxAppSaysThem()
    {
        Assert.Equal("500 Hz", EffectText.Hz(500));
        Assert.Equal("1.5 kHz", EffectText.Hz(1500));
        Assert.Equal("20.0 kHz", EffectText.Hz(20000));
    }

    [Fact]
    public void EachEffectSaysWhatItDoesNow()
    {
        Assert.Equal("Low cut: off. For every song, on every speaker.", EffectText.LowTip(20));
        Assert.Equal("Low cut: takes out the bass below 120 Hz. For every song, on every speaker.", EffectText.LowTip(120));
        Assert.Equal("High cut: off. For every song, on every speaker.", EffectText.HighTip(20000));
        Assert.Equal("High cut: takes out the sounds above 8.0 kHz. For every song, on every speaker.", EffectText.HighTip(8000));
        Assert.Equal("Reverb: off. For every song, on every speaker.", EffectText.ReverbTip(0));
        Assert.Equal("Reverb: 42 %, a room around the music. For every song, on every speaker.", EffectText.ReverbTip(42));
    }
}

/// <summary>The lyrics editor's Tap Timing (the Linux app's): Enter stamps the chosen line with the playing time,
/// then the next line is chosen; at the end, nothing more.</summary>
public class TapTimingTests
{
    [Fact]
    public void StampingWalksDownTheLines()
    {
        var times = new List<double?> { null, null, null };
        var next = TapTiming.Stamp(times, 0, 12.5);
        Assert.Equal(12.5, times[0]);
        Assert.Equal(1, next);
        next = TapTiming.Stamp(times, next, 15.0);
        Assert.Equal(2, next);
        Assert.Equal(3, TapTiming.Stamp(times, next, 18.0)); // the end
        Assert.Equal(3, TapTiming.Stamp(times, 3, 20.0)); // nothing past it
        Assert.Equal(new double?[] { 12.5, 15.0, 18.0 }, times);
    }

    [Fact]
    public void TappingAgainRetimesEachLineInTurn()
    {
        // (the Linux editor chooses the very next line: a line timed already gets the new time)
        var times = new List<double?> { null, 9.0, null };
        Assert.Equal(1, TapTiming.Stamp(times, 0, 4.0));
        Assert.Equal(2, TapTiming.Stamp(times, 1, 7.0));
        Assert.Equal(7.0, times[1]);
    }
}

/// <summary>Now Playing's background follows the beat (#56), as backdrop.rs's tick: a kick swells the art at
/// once and pushes the flow ahead for a moment; strong bass flows it faster.</summary>
public class BeatFollowerTests
{
    private const double Frame = 1.0 / 60;

    private static void For(BeatFollower beat, double seconds, float hit, float bass)
    {
        for (var t = 0.0; t < seconds - 1e-9; t += Frame) beat.Step(Frame, hit, bass);
    }

    [Fact]
    public void AKickSwellsAtOnceAndFadesWithinAThirdOfASecond()
    {
        var beat = new BeatFollower();
        beat.Step(Frame, 0, 0);
        beat.Step(Frame, 1, 0);
        Assert.Equal(BeatFollower.SwellSize, beat.Swell, 6);
        For(beat, 1.0 / 3, 0, 0);
        Assert.Equal(0, beat.Swell, 9);
    }

    [Fact]
    public void ARiseOfAFifthOrLessIsNoKick()
    {
        var beat = new BeatFollower();
        beat.Step(Frame, 0.1f, 0);
        beat.Step(Frame, 0.25f, 0);
        Assert.Equal(1, beat.Speed, 9);
        beat.Step(Frame, 0.55f, 0); // a rise of 0.3: a kick
        Assert.True(beat.Speed > 10, $"pushed: {beat.Speed}");
    }

    [Fact]
    public void StrongBassSpeedsTheFlow()
    {
        var beat = new BeatFollower();
        For(beat, 1, 0, 1);
        Assert.InRange(beat.Speed, 4 * 0.99, 4);
    }

    [Fact]
    public void ThePushSettles()
    {
        var beat = new BeatFollower();
        beat.Step(Frame, 1, 0);
        var pushed = beat.Speed - 1;
        Assert.Equal(BeatFollower.Push, pushed, 6);
        For(beat, 0.36, 1, 0); // (the beat held: no new kick)
        Assert.True(beat.Speed - 1 < 0.05 * pushed, $"left: {beat.Speed - 1}");
    }

    [Fact]
    public void ThePulseIsReadAtTheSongsMoment()
    {
        float[] level = { 0.1f, 0.5f, 0.9f };
        Assert.Equal(0.5f, BeatFollower.Sample(level, 10, 0.05, 0.16));
        Assert.Equal(0f, BeatFollower.Sample(level, 10, 0.05, 0.0)); // before its first value
        Assert.Equal(0f, BeatFollower.Sample(level, 10, 0.05, 9.0)); // past its end
    }
}

/// <summary>The app's own pop-ups (the update, the rating) wait for a free moment, as the GTK app's
/// pop_up_when_free: never over the sunrise, the first-start guide, or another dialog; never hidden.</summary>
public class UpdateGateTests
{
    [Fact]
    public void ItShowsWhenAllIsFree() => Assert.True(UpdateGate.MayShow(windowSeen: true, sunriseUp: false, guideUp: false, guideSeen: true, dialogOpen: false));

    [Fact]
    public void NeverOverTheSunriseTheGuideOrADialog()
    {
        Assert.False(UpdateGate.MayShow(true, sunriseUp: true, false, true, false));
        Assert.False(UpdateGate.MayShow(true, false, guideUp: true, true, false));
        Assert.False(UpdateGate.MayShow(true, false, false, guideSeen: false, false));
        Assert.False(UpdateGate.MayShow(true, false, false, true, dialogOpen: true));
    }

    [Fact]
    public void ItWaitsWhileTheWindowIsHidden() => Assert.False(UpdateGate.MayShow(windowSeen: false, false, false, true, false));
}
