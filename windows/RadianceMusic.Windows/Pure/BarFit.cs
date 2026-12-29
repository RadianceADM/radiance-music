namespace RadianceMusic;

/// <summary>
/// The player bar's end (heart, mute, the volume slider, Lyrics, Queue: four 36 px buttons, 6 px
/// apart): where its column can't hold it all, the slider shrinks, then goes, so the heart stays.
/// </summary>
public static class BarFit
{
    public const double Slider = 120, MinSlider = 60, Middle = 640;
    /// <summary>The quality pill's widest ("Loading…", then what's playing, as the Linux bar's), and its gap.</summary>
    public const double Pill = 200, PillGap = 6;
    /// <summary>The five buttons (heart, mute, Mixer, Lyrics, Queue) and their five gaps (the slider's own included).</summary>
    public const double EndWithoutSlider = 5 * 36 + 5 * 6;

    /// <summary>Sing's button and its gap (#1758): in the bar only where the whole slider still fits beside it; it's in the
    /// sidebar at every width.</summary>
    public const double SingButton = 36 + 6;

    public static bool Sing(double inner) => Side(inner) >= EndWithoutSlider + Slider + SingButton;

    /// <summary>The quality pill's widest here: it makes room for Sing's button.</summary>
    public static double PillWidth(double inner) => Math.Min(Pill, Side(inner) - EndWithoutSlider - Slider - PillGap - SingButton);

    /// <summary>The end column's width in a bar `inner` px wide (columns 1* | 2*, at most 640 | 1*).</summary>
    public static double Side(double inner) => inner / 2 > Middle ? (inner - Middle) / 2 : inner / 4;

    /// <summary>The slider's width (0: hidden).</summary>
    public static double Volume(double inner)
    {
        var room = Math.Min(Slider, Math.Floor(Side(inner) - EndWithoutSlider));
        return room >= MinSlider ? room : 0;
    }

    /// <summary>The quality pill shows: only where the whole slider fits beside it (the Linux bar hides it on smaller windows too).</summary>
    public static bool Quality(double inner) => Side(inner) >= EndWithoutSlider + Slider + Pill + PillGap;
}
