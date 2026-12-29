namespace RadianceMusic;

/// <summary>
/// Sing's pitch lane (#1758): where a moment of the song and a note (MIDI) go in it. It slides with the song, now a
/// little left of the middle; `calm` (Windows' animations off): it turns a page every few seconds instead.
/// </summary>
public readonly record struct SingLane(double From, double Low, double High, double Width, double Height)
{
    public const double Before = 3, After = 4, Span = Before + After;

    public static SingLane Of(double at, double low, double high, double width, double height, bool calm) =>
        new(calm ? Math.Floor(at / Span) * Span : at - Before, low, high, width, height);

    public double X(double at) => (at - From) / Span * Width;

    public double Y(double midi) => Height - (midi - Low) / Math.Max(1, High - Low) * Height;

    public bool Shows(double at) => at >= From && at <= From + Span;

    /// <summary>The page's sizes for its room: (the line sung, the next line, the lane's height).</summary>
    public static (double Now, double Next, double Lane) Sizes(double width, double height) =>
        width < 700 || height < 560 ? (26, 17, 96) : width >= 1400 && height >= 800 ? (64, 32, 240) : (38, 21, 150);
}
