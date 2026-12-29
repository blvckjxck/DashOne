// LhmHelper: крошечный .NET Framework процесс, который только опрашивает
// LibreHardwareMonitor и печатает сенсоры одной строкой JSON в секунду.
// Rust-сервер спавнит его (как раньше Python спавнил DXGI-хелпер) и применяет
// свою логику маппинга сенсоров в телеметрию — маппинг живёт в Rust (sensors.rs),
// поэтому этот хелпер намеренно глупый: только дамп научно сырого списка.
using System;
using System.Globalization;
using System.IO;
using System.Text;
using System.Threading;
using LibreHardwareMonitor.Hardware;

internal static class Program
{
    private static string Esc(string s)
    {
        if (s == null) return "";
        var sb = new StringBuilder(s.Length + 8);
        foreach (char c in s)
        {
            switch (c)
            {
                case '"': sb.Append("\\\""); break;
                case '\\': sb.Append("\\\\"); break;
                case '\n': sb.Append("\\n"); break;
                case '\r': sb.Append("\\r"); break;
                case '\t': sb.Append("\\t"); break;
                default:
                    if (c < 0x20) sb.Append("\\u").Append(((int)c).ToString("x4", CultureInfo.InvariantCulture));
                    else sb.Append(c);
                    break;
            }
        }
        return sb.ToString();
    }

    private static string Num(float? v)
    {
        if (!v.HasValue || float.IsNaN(v.Value) || float.IsInfinity(v.Value)) return "null";
        return v.Value.ToString(CultureInfo.InvariantCulture);
    }

    private static int Main()
    {
        Console.OutputEncoding = new UTF8Encoding(false);
        var computer = new Computer();
        computer.IsCpuEnabled = true;
        computer.IsGpuEnabled = true;
        computer.IsMemoryEnabled = true;
        computer.IsMotherboardEnabled = true;
        try { computer.Open(); }
        catch (Exception ex)
        {
            Console.Error.WriteLine("LhmHelper: Open failed: " + ex.Message);
            return 1;
        }

        var sw = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false));
        sw.AutoFlush = true;
        try
        {
            while (true)
            {
                var sb = new StringBuilder();
                sb.Append("{\"sensors\":[");
                bool first = true;
                foreach (var hw in computer.Hardware)
                {
                    try { hw.Update(); } catch { continue; }
                    foreach (var sub in hw.SubHardware)
                    {
                        try { sub.Update(); } catch { }
                    }
                    string hwType = hw.HardwareType.ToString();
                    string hwName = hw.Name ?? "";
                    foreach (ISensor s in hw.Sensors)
                    {
                        float? val = null;
                        try { val = s.Value; } catch { }
                        if (!first) sb.Append(',');
                        first = false;
                        sb.Append("{\"hw\":\"").Append(Esc(hwName))
                          .Append("\",\"hwType\":\"").Append(Esc(hwType))
                          .Append("\",\"name\":\"").Append(Esc(s.Name ?? ""))
                          .Append("\",\"type\":\"").Append(Esc(s.SensorType.ToString()))
                          .Append("\",\"value\":").Append(Num(val)).Append('}');
                    }
                }
                sb.Append("]}");
                sw.WriteLine(sb.ToString());
                sw.Flush();
                Thread.Sleep(1000);
            }
        }
        catch (IOException)
        {
            // stdout закрыт родителем (Rust-сервер завершился) — тихий выход.
            return 0;
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine("LhmHelper: " + ex.Message);
            return 1;
        }
        finally
        {
            try { computer.Close(); } catch { }
        }
    }
}
