using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using RadianceMusic.Native;

namespace RadianceMusic.Dialogs;

/// <summary>
/// Microphone (Sing's top, and Settings › Playing), as the Linux app's (src/ui/mic.rs): the mic's input and channel,
/// the output, Hear Myself, what you listen on, the measured delay, Line Up My Voice, and a 5-second test. Every
/// change is kept at once, and a Sing going on takes it at once.
/// </summary>
internal static class MicrophoneDialog
{
    public static async Task Show(EngineHub hub, XamlRoot root)
    {
        var secondary = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"];
        var caption = (Style)Application.Current.Resources["CaptionTextBlockStyle"];
        var form = new StackPanel { Spacing = 16 };
        TextBlock Says(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap, Style = caption, Foreground = secondary };
        void Group(string glyph, string title)
        {
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(0, 4, 0, -8) };
            row.Children.Add(new FontIcon { Glyph = glyph, FontSize = 16 });
            row.Children.Add(new TextBlock { Text = title, Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"] });
            form.Children.Add(row);
        }

        // asked off the window's thread: drivers take their time
        var devices = new MicDevicesView(Array.Empty<MicDeviceView>(), Array.Empty<MicDeviceView>());
        var s = hub.Engine.MicSettings();
        var setting = true;
        // nothing is kept until the device list is in (an empty list would save empty devices)
        var loaded = false;

        Group("\uE720", "Your Mic");
        form.Children.Add(Says("The interface or mic you sing into. The M-Audio AIR's own driver (ASIO) gives the shortest delay."));
        var input = new ComboBox { Header = "Input", HorizontalAlignment = HorizontalAlignment.Stretch };
        var channel = new NumberBox { Header = "Channel: which of the interface's inputs the mic is plugged into", Minimum = 1, Maximum = 32, SmallChange = 1, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline, HorizontalAlignment = HorizontalAlignment.Stretch };
        form.Children.Add(input);
        form.Children.Add(channel);

        Group("\uE7F5", "Where You Hear It");
        form.Children.Add(Says("The song and your voice go out together here while you sing."));
        var output = new ComboBox { Header = "Output", HorizontalAlignment = HorizontalAlignment.Stretch };
        var hear = new ToggleSwitch { Header = "Hear Myself", IsOn = s.HearMyself };
        var phones = new ComboBox { Header = "Listening On (on speakers, keep Hear Myself off)", HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (var p in new[] { "Ask me", "Headphones", "Speakers" }) phones.Items.Add(p);
        phones.SelectedIndex = s.Headphones switch { null => 0, true => 1, _ => 2 };
        form.Children.Add(output);
        form.Children.Add(hear);
        form.Children.Add(Says("Your voice through the app, with auto-tune and reverb. Off: the interface's own Direct Monitor (no delay at all); auto-tune and reverb go into the recording only."));
        form.Children.Add(phones);

        Group("\uE916", "Delay");
        var delay = Says(hub.Engine.MicDelay());
        form.Children.Add(delay);
        var nudge = new NumberBox { Header = "Line Up My Voice: earlier or later in recordings and the score (ms)", Minimum = -100, Maximum = 100, SmallChange = 5, Value = s.NudgeMs, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline, HorizontalAlignment = HorizontalAlignment.Stretch };
        form.Children.Add(nudge);
        var testNote = Says("Hear yourself for 5 seconds, as Sing will sound.");
        Button test = null!;
        test = Pages.PageKit.IconButton("\uE768", "Test", async () =>
        {
            if (!loaded) return;
            test.IsEnabled = false;
            testNote.Text = "Sing something…";
            try
            {
                await Task.Run(hub.Engine.TestMic);
                testNote.Text = "Hear yourself for 5 seconds, as Sing will sound.";
            }
            catch (EngineException.Failed e)
            {
                testNote.Text = e.v1;
            }
            catch (Exception)
            {
                testNote.Text = "The test couldn't run. Try again.";
            }
            try { delay.Text = hub.Engine.MicDelay(); } catch (Exception) { }
            test.IsEnabled = true;
        });
        form.Children.Add(test);
        form.Children.Add(testNote);

        void Fill()
        {
            setting = true;
            input.Items.Clear();
            input.Items.Add("Automatic: the M-Audio AIR when it's connected");
            foreach (var d in devices.Inputs) input.Items.Add(d.Name);
            input.SelectedIndex = Array.FindIndex(devices.Inputs, d => d.Id == s.Input) + 1;
            output.Items.Clear();
            output.Items.Add("Automatic: the M-Audio AIR when it's connected");
            foreach (var d in devices.Outputs) output.Items.Add(d.Name);
            output.SelectedIndex = Array.FindIndex(devices.Outputs, d => d.Id == s.Output) + 1;
            Channels();
            channel.Value = Math.Min(s.Channel, channel.Maximum);
            hear.IsOn = s.HearMyself;
            phones.SelectedIndex = s.Headphones switch { null => 0, true => 1, _ => 2 };
            nudge.Value = s.NudgeMs;
            setting = false;
        }
        void Channels() => channel.Maximum = input.SelectedIndex > 0 ? devices.Inputs[input.SelectedIndex - 1].Channels : 2;
        void Keep()
        {
            if (setting || !loaded) return;
            // the one chosen is in the list even while it's unplugged: it stays chosen until another is picked
            var inId = input.SelectedIndex > 0 ? devices.Inputs[input.SelectedIndex - 1].Id : "";
            var outId = output.SelectedIndex > 0 ? devices.Outputs[output.SelectedIndex - 1].Id : "";
            s = new MicView(inId, (uint)(double.IsNaN(channel.Value) ? 1 : channel.Value), outId, hear.IsOn, phones.SelectedIndex switch { 1 => true, 2 => false, _ => null }, (int)(double.IsNaN(nudge.Value) ? 0 : nudge.Value));
            hub.Engine.SetMicSettings(s);
        }
        input.SelectionChanged += (_, _) =>
        {
            if (!setting) Channels();
            Keep();
        };
        output.SelectionChanged += (_, _) => Keep();
        phones.SelectionChanged += (_, _) => Keep();
        hear.Toggled += (_, _) => Keep();
        channel.ValueChanged += (_, _) => Keep();
        nudge.ValueChanged += (_, _) => Keep();
        Fill();
        // live only once the device list is in
        void Live(bool on) => input.IsEnabled = output.IsEnabled = channel.IsEnabled = hear.IsEnabled = phones.IsEnabled = nudge.IsEnabled = test.IsEnabled = on;
        Live(false);

        var dialog = new ContentDialog
        {
            XamlRoot = root,
            Title = "Microphone",
            Content = new ScrollViewer { Content = form, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, Padding = new Thickness(0, 0, 16, 0) },
            CloseButtonText = "Close",
            CornerRadius = new CornerRadius(16),
        };
        dialog.Resources["ContentDialogMaxWidth"] = 600.0;
        dialog.Opened += async (_, _) =>
        {
            try
            {
                devices = await Task.Run(hub.Engine.MicDevices);
                s = hub.Engine.MicSettings();
                Fill();
                loaded = true;
                Live(true);
            }
            catch (Exception)
            {
                // the controls stay off: nothing is saved over what's kept
                testNote.Text = "The microphones couldn't be listed. Close this and try again.";
            }
        };
        await dialog.ShowAsync();
    }
}
