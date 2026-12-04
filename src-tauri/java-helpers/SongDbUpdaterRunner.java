import bms.player.beatoraja.song.SQLiteSongDatabaseAccessor;
import bms.player.beatoraja.song.SongInformationAccessor;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.List;

public class SongDbUpdaterRunner {
    private static void invokeUpdate(
        SQLiteSongDatabaseAccessor db,
        String targetPath,
        String[] bmsRoots,
        boolean updateAll,
        SongInformationAccessor info
    ) throws Exception {
        try {
            Method m5 = db.getClass().getMethod(
                "updateSongDatas",
                String.class, String[].class, boolean.class, boolean.class, SongInformationAccessor.class
            );
            m5.invoke(db, targetPath, bmsRoots, updateAll, true, info);
            return;
        } catch (NoSuchMethodException ignored) {}

        Method m4 = db.getClass().getMethod(
            "updateSongDatas",
            String.class, String[].class, boolean.class, SongInformationAccessor.class
        );
        m4.invoke(db, targetPath, bmsRoots, updateAll, info);
    }

    public static void main(String[] args) throws Exception {
        String songDbPath = args[0];
        String songInfoPath = args[1];
        String rootsFile = args[2];
        String targetsFile = args[3];
        boolean updateAll = args.length > 4 && "true".equalsIgnoreCase(args[4]);

        List<String> rootLines = Files.readAllLines(Paths.get(rootsFile), StandardCharsets.UTF_8);
        String[] bmsRoots = rootLines.stream().map(String::trim).filter(s -> !s.isEmpty()).toArray(String[]::new);

        SQLiteSongDatabaseAccessor db = new SQLiteSongDatabaseAccessor(songDbPath, bmsRoots);
        SongInformationAccessor info = null;
        if (songInfoPath != null && !songInfoPath.isEmpty()) {
            try {
                info = new SongInformationAccessor(songInfoPath);
            } catch (Throwable ignored) {}
        }

        if ("__ALL__".equals(targetsFile)) {
            System.out.println("RAJA_SONG_PROGRESS|0|1|Full library rebuild...");
            System.out.flush();
            invokeUpdate(db, null, bmsRoots, updateAll, info);
            System.out.println("RAJA_SONG_PROGRESS|1|1|Done");
            System.out.flush();
        } else {
            List<String> targets = Files.readAllLines(Paths.get(targetsFile), StandardCharsets.UTF_8);
            int total = (int) targets.stream().map(String::trim).filter(s -> !s.isEmpty()).count();
            int idx = 0;
            for (String raw : targets) {
                String folder = raw.trim();
                if (folder.isEmpty()) continue;
                idx++;
                System.out.println("RAJA_SONG_PROGRESS|" + idx + "|" + total + "|" + folder);
                System.out.flush();
                try {
                    invokeUpdate(db, folder, bmsRoots, updateAll, info);
                } catch (Throwable t) {
                    System.err.println("Error updating " + folder + ": " + t.getMessage());
                }
            }
        }
        System.out.println("RAJA_SONG_DONE");
    }
}
