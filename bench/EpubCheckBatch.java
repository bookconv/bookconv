import com.adobe.epubcheck.api.EpubCheck;
import com.adobe.epubcheck.reporting.CheckingReport;
import java.io.PrintWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Locale;

/** Run the official checker for each EPUB in one JVM and retain its JSON reports. */
class EpubCheckBatch {
  public static void main(String[] args) throws Exception {
    Locale.setDefault(Locale.ENGLISH);
    Path epubs = Path.of(args[0]);
    Path reports = Path.of(args[1]);
    int worker = Integer.parseInt(args[2]);
    int workers = Integer.parseInt(args[3]);
    try (var entries = Files.list(epubs)) {
      var paths = entries.filter(path -> path.toString().endsWith(".epub")).sorted().toList();
      int done = 0;
      for (int i = worker; i < paths.size(); i += workers) {
        Path epub = paths.get(i);
        String name = epub.getFileName().toString();
        Path json = reports.resolve(name + ".json");
        if (Files.isRegularFile(json) && Files.size(json) > 0) {
          continue;
        }
        Path temporary = reports.resolve(name + ".part");
        try {
          try (PrintWriter output = new PrintWriter(Files.newBufferedWriter(temporary))) {
            CheckingReport report = new CheckingReport(output, name);
            report.initialize();
            EpubCheck check = new EpubCheck(epub.toFile(), report);
            check.doValidate();
            report.generate();
            report.close();
          }
          Files.move(temporary, json);
        } catch (RuntimeException error) {
          Files.deleteIfExists(temporary);
          System.err.println(name + ": " + error);
        }
        done++;
        if (done % 25 == 0 || i + workers >= paths.size()) {
          System.out.println("EPUBCheck worker " + (worker + 1) + ": " + done + " reports");
        }
      }
    }
  }
}
