import bms.player.beatoraja.TableDataAccessor;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.List;

public class TableUpdaterRunner {
    public static void main(String[] args) throws Exception {
        String tableDir = args[0];
        String urlListPath = args[1];
        boolean newOnly = args.length > 2 && "new".equalsIgnoreCase(args[2]);
        List<String> urls = Files.readAllLines(Paths.get(urlListPath), StandardCharsets.UTF_8);
        TableDataAccessor accessor = new TableDataAccessor(tableDir);
        int total = urls.size();
        int idx = 0;
        for (String u : urls) {
            String trimmed = u.trim();
            if (trimmed.isEmpty()) continue;
            idx++;
            System.out.println("RAJA_TABLE_PROGRESS|" + idx + "|" + total + "|" + trimmed);
            System.out.flush();
            try {
                if (newOnly) {
                    accessor.loadNewTableData(new String[]{ trimmed });
                } else {
                    accessor.updateTableData(new String[]{ trimmed });
                }
            } catch (Throwable t) {
                System.err.println("Failed to update table " + trimmed + ": " + t.getMessage());
            }
        }
        System.out.println("RAJA_TABLE_DONE|" + idx);
    }
}
