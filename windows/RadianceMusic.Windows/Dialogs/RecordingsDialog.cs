using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using RadianceMusic.Native;

namespace RadianceMusic.Dialogs;

/// <summary>
/// Karaoke Recordings (Settings › Playing), as the Linux app's: what you recorded in Sing, newest first: play it, show
/// it in its folder, or delete it (to the Recycle Bin; asked in its row, since a dialog can't open over a dialog).
/// </summary>
internal static class RecordingsDialog
{
    public static async Task Show(EngineHub hub, XamlRoot root)
    {
        var secondary = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"];
        var caption = (Style)Application.Current.Resources["CaptionTextBlockStyle"];
        var form = new StackPanel { Spacing = 8 };
        var rows = new StackPanel { Spacing = 8 };
        form.Children.Add(new TextBlock { Text = "Kept in Music › Radiance Music › Karaoke, as FLAC: your voice with the song.", TextWrapping = TextWrapping.Wrap, Foreground = secondary });
        form.Children.Add(rows);

        void Open(string program, string arguments)
        {
            try
            {
                System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(program, arguments) { UseShellExecute = true });
            }
            catch (Exception e)
            {
                Crash.Note("karaoke recordings: " + e.Message);
                App.Window?.Say("It couldn't be opened: " + e.Message);
            }
        }

        Button Small(string glyph, string tip, Action click)
        {
            var b = new Button { Content = new FontIcon { Glyph = glyph, FontSize = 14 }, Width = 36, Height = 36, Padding = new Thickness(0), CornerRadius = new CornerRadius(999), VerticalAlignment = VerticalAlignment.Center };
            ToolTipService.SetToolTip(b, tip);
            AutomationProperties.SetName(b, tip);
            b.Click += (_, _) => click();
            Motion.AddPressScale(b);
            return b;
        }

        void Fill()
        {
            rows.Children.Clear();
            var all = hub.Engine.SingRecordings();
            if (all.Length == 0)
            {
                rows.Children.Add(new TextBlock { Text = "No recordings yet", Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"], Margin = new Thickness(0, 8, 0, 0) });
                rows.Children.Add(new TextBlock { Text = "In Sing, tap Record: your voice and the song are kept here.", TextWrapping = TextWrapping.Wrap, Style = caption, Foreground = secondary });
            }
            foreach (var r in all)
            {
                var row = new Grid { ColumnSpacing = 6 };
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                var words = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
                words.Children.Add(new TextBlock { Text = r.Name, TextWrapping = TextWrapping.Wrap });
                words.Children.Add(new TextBlock { Text = $"Score {r.Score} · {DateTimeOffset.FromUnixTimeSeconds(r.At).ToLocalTime():MMM d, yyyy h:mm tt}", Style = caption, Foreground = secondary });
                row.Children.Add(words);
                Button delete = null!;
                delete = Small("\uE74D", "Delete it (to the Recycle Bin)", () =>
                {
                    var sure = Pages.PageKit.IconButton("\uE74D", "Delete", () =>
                    {
                        try
                        {
                            hub.Engine.DeleteSingRecording(r.File);
                            App.Window?.Say("Recording moved to the Recycle Bin");
                        }
                        catch (EngineException.Failed e)
                        {
                            App.Window?.Say("It couldn't be deleted: " + e.v1);
                        }
                        Fill();
                    });
                    var ask = new StackPanel { Spacing = 10, MaxWidth = 280 };
                    ask.Children.Add(new TextBlock { Text = "Delete this recording? It goes to the Recycle Bin: you can still bring it back from there.", TextWrapping = TextWrapping.Wrap });
                    ask.Children.Add(sure);
                    var flyout = new Flyout { Content = ask };
                    sure.Click += (_, _) => flyout.Hide();
                    flyout.ShowAt(delete);
                });
                foreach (var b in new[] { Small("\uE768", "Play it", () => Open(r.File, "")), Small("\uE838", "Show it in its folder", () => Open("explorer.exe", $"/select,\"{r.File}\"")), delete })
                {
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    Grid.SetColumn(b, row.ColumnDefinitions.Count - 1);
                    row.Children.Add(b);
                }
                rows.Children.Add(new Border { Child = row, CornerRadius = new CornerRadius(12), Padding = new Thickness(14, 10, 10, 10), Background = (Brush)Application.Current.Resources["CardBackgroundFillColorDefaultBrush"] });
            }
        }
        Fill();

        var dialog = new ContentDialog
        {
            XamlRoot = root,
            Title = "Karaoke Recordings",
            Content = new ScrollViewer { Content = form, VerticalScrollBarVisibility = ScrollBarVisibility.Auto },
            CloseButtonText = "Close",
            CornerRadius = new CornerRadius(16),
        };
        dialog.Resources["ContentDialogMaxWidth"] = 640.0;
        await dialog.ShowAsync();
    }
}
