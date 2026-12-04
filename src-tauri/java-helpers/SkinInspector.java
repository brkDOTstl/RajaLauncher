import bms.player.beatoraja.Config;
import bms.player.beatoraja.SkinConfig;
import bms.player.beatoraja.skin.Skin;
import bms.player.beatoraja.skin.SkinHeader;
import bms.player.beatoraja.skin.SkinLoader;
import bms.player.beatoraja.skin.SkinType;
import bms.player.beatoraja.skin.json.JSONSkinLoader;
import bms.player.beatoraja.skin.json.JsonSkin;
import bms.player.beatoraja.skin.lr2.LR2SkinHeaderLoader;
import bms.player.beatoraja.skin.lua.LuaSkinLoader;
import bms.player.beatoraja.skin.property.TimerProperty;
import com.badlogic.gdx.utils.IntIntMap;
import com.badlogic.gdx.utils.Json;
import com.badlogic.gdx.utils.ObjectMap;
import java.io.BufferedReader;
import java.io.File;
import java.io.InputStreamReader;
import java.nio.charset.Charset;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.*;

public class SkinInspector {
    static final String HEADLESS_LUA_STUBS =
        "local noop_zero = function() return 0 end\n" +
        "local noop_false = function() return false end\n" +
        "local noop_str = function() return '' end\n" +
        "local noop = function() end\n" +
        "local ms = setmetatable({\n" +
        "  option = noop_false,\n" +
        "  number = noop_zero,\n" +
        "  float_number = noop_zero,\n" +
        "  text = noop_str,\n" +
        "  timer = function() return -9223372036854775808 end,\n" +
        "  timer_off_value = -9223372036854775808,\n" +
        "  rate = noop_zero,\n" +
        "  time = noop_zero,\n" +
        "  event_exec = noop,\n" +
        "  event_index = noop_zero,\n" +
        "  set_float = noop,\n" +
        "  audio_play = noop,\n" +
        "  audio_loop = noop,\n" +
        "  audio_stop = noop,\n" +
        "  judge = noop_zero,\n" +
        "  exscore = noop_zero,\n" +
        "  gauge = function() return 0.8 end,\n" +
        "  gauge_type = noop_zero,\n" +
        "  volume_sys = function() return 0.5 end,\n" +
        "  volume_key = function() return 0.5 end,\n" +
        "  volume_bg = function() return 0.5 end,\n" +
        "}, { __index = function() return noop_zero end })\n" +
        "main_state = ms\n" +
        "if package and package.loaded then package.loaded['main_state'] = ms end\n" +
        "local tu = setmetatable({ now_timer = noop_zero, now_micro_timer = noop_zero, is_timer_on = noop_false, is_timer_off = function() return true end }, { __index = function() return noop_zero end })\n" +
        "timer_util = tu\n" +
        "if package and package.loaded then package.loaded['timer_util'] = tu end\n" +
        "local eu = setmetatable({}, { __index = function() return noop end })\n" +
        "event_util = eu\n" +
        "if package and package.loaded then package.loaded['event_util'] = eu end\n";

    static class HeadlessLuaLoader extends LuaSkinLoader {
        public SkinHeader capturedHeader;
        public JsonSkin.Skin capturedSkin;
        public ObjectMap<String, String> capturedFilemap;

        public HeadlessLuaLoader() {
            super();
            try {
                this.lua.exec(HEADLESS_LUA_STUBS);
            } catch (Throwable ignored) {}
        }

        @Override
        protected Skin loadJsonSkin(SkinHeader header, JsonSkin.Skin sk, SkinType type, SkinConfig.Property property, Path p) {
            this.capturedHeader = header;
            this.capturedSkin = sk;
            this.capturedFilemap = this.filemap;
            return null;
        }
    }

    static class HeadlessJsonLoader extends JSONSkinLoader {
        public SkinHeader capturedHeader;
        public JsonSkin.Skin capturedSkin;
        public ObjectMap<String, String> capturedFilemap;

        public HeadlessJsonLoader() { super(); }

        @Override
        protected Skin loadJsonSkin(SkinHeader header, JsonSkin.Skin sk, SkinType type, SkinConfig.Property property, Path p) {
            this.capturedHeader = header;
            this.capturedSkin = sk;
            this.capturedFilemap = this.filemap;
            return null;
        }
    }

    // ---- Lightweight AST structs used by headless LR2 CSV parser ----
    static class SimpleSource {
        String id;
        String pattern;
        String resolvedPath;
    }

    static class SimpleSprite {
        String id;
        String srcId;
        String kind;
        int x, y, w, h, divx, divy, cycle, timerId;
        int digit, align, space;
    }

    static class SimpleKeyframe {
        int time, x, y, w, h, a, r, g, b, angle, acc;
    }

    static class SimpleDest {
        String id;
        int blend;
        int loopTime;
        int timerId;
        List<Integer> offsetIds = new ArrayList<>();
        List<SimpleKeyframe> keyframes = new ArrayList<>();
    }

    static class SimpleLane {
        int index;
        int x, y, w, h, noteH;
        String noteId = "";
        String lnStartId = "";
        String lnBodyId = "";
        String lnEndId = "";
        String mineId = "";
    }

    static class SimpleJudge {
        int index;
        boolean shift;
        List<SimpleDest> images = new ArrayList<>();
        List<SimpleDest> numbers = new ArrayList<>();
    }

    static String normalizeLr2Path(String raw) {
        if (raw == null) return "";
        String s = raw.trim().replace('\\', '/');
        while (s.startsWith("./")) {
            s = s.substring(2);
        }
        String low = s.toLowerCase(Locale.ROOT);
        if (low.startsWith("lr2files/theme/")) {
            return "skin/" + s.substring(15);
        }
        if (low.equals("lr2files/theme")) {
            return "skin";
        }
        return s;
    }

    static File resolveWithImageFallback(File f) {
        if (f == null) return null;
        if (f.exists()) return f;
        File parent = f.getParentFile();
        String name = f.getName();
        int dot = name.lastIndexOf('.');
        String stem = dot > 0 ? name.substring(0, dot) : name;
        if (parent != null && parent.isDirectory()) {
            String[] exts = new String[] { ".png", ".bmp", ".tga", ".jpg", ".jpeg", ".webp" };
            for (String ext : exts) {
                File alt = new File(parent, stem + ext);
                if (alt.isFile()) return alt;
            }
        }
        return f;
    }

    static File resolveLr2WildcardFile(String rawPath, ObjectMap<String, String> filemap, String skinDir) {
        if (rawPath == null || rawPath.trim().isEmpty()) return null;
        String norm = normalizeLr2Path(rawPath);
        if (norm.equalsIgnoreCase("continue") || norm.equalsIgnoreCase(".dummy") || norm.equalsIgnoreCase("dummy")) {
            return null;
        }
        // Check custom filemap override first (both raw and normalized keys)
        String chosen = null;
        if (filemap != null) {
            for (ObjectMap.Entry<String, String> entry : filemap.entries()) {
                if (entry.key == null || entry.value == null || entry.value.isEmpty()) continue;
                String kNorm = normalizeLr2Path(entry.key);
                if (kNorm.equalsIgnoreCase(norm) || entry.key.equalsIgnoreCase(rawPath)) {
                    chosen = entry.value;
                    break;
                }
            }
        }

        // If path has a wildcard `*`, resolve it directly (honoring chosen filename / stem or first match)
        int star = norm.indexOf('*');
        if (star >= 0) {
            String before = norm.substring(0, star);
            String after = norm.substring(star + 1);
            int slash = before.lastIndexOf('/');
            String dirStr = slash >= 0 ? before.substring(0, slash) : ".";
            String prefix = slash >= 0 ? before.substring(slash + 1).toLowerCase(Locale.ROOT) : before.toLowerCase(Locale.ROOT);
            String suffix = after.toLowerCase(Locale.ROOT);

            File dir = new File(dirStr);
            if (!dir.isDirectory() && skinDir != null && !skinDir.isEmpty()) {
                dir = new File(skinDir, dirStr);
            }
            if (!dir.isDirectory()) return null;

            // If user selected a specific filename (or stem like "#DEFAULT" / "LR2 default"), try it first
            if (chosen != null && !chosen.equalsIgnoreCase("Random")) {
                File exact = resolveWithImageFallback(new File(dir, chosen));
                if (exact != null && exact.exists()) return exact;
                File[] list = dir.listFiles();
                if (list != null) {
                    String chosenLow = chosen.toLowerCase(Locale.ROOT);
                    for (File cand : list) {
                        String cn = cand.getName().toLowerCase(Locale.ROOT);
                        int dot = cn.lastIndexOf('.');
                        String stem = dot > 0 ? cn.substring(0, dot) : cn;
                        if (cn.equals(chosenLow) || stem.equals(chosenLow)) {
                            return cand;
                        }
                    }
                }
            }

            // Fallback: pick first matching file in directory (preferring #DEFAULT / DEFAULT if present)
            File[] list = dir.listFiles();
            if (list != null && list.length > 0) {
                Arrays.sort(list, Comparator.comparing(File::getName, String.CASE_INSENSITIVE_ORDER));
                File fallback = null;
                boolean suffixIsImg = suffix.equals(".png") || suffix.equals(".bmp") || suffix.equals(".tga") || suffix.equals(".jpg") || suffix.equals(".jpeg");
                for (File cand : list) {
                    String cn = cand.getName().toLowerCase(Locale.ROOT);
                    boolean match = cn.startsWith(prefix) && (suffix.isEmpty() || cn.endsWith(suffix) || (suffixIsImg && (cn.endsWith(".png") || cn.endsWith(".bmp") || cn.endsWith(".tga") || cn.endsWith(".jpg"))));
                    if (!match) continue;
                    if (cn.contains("default")) return cand;
                    if (fallback == null) fallback = cand;
                }
                if (fallback != null) return fallback;
            }
            return null;
        }

        File direct = resolveWithImageFallback(new File(norm));
        if (direct != null && direct.exists()) return direct;
        try {
            File viaLoader = SkinLoader.getPath(norm, filemap != null ? filemap : new ObjectMap<>());
            if (viaLoader != null && viaLoader.exists()) return viaLoader;
        } catch (Throwable ignored) {}
        return null;
    }

    static class Lr2CsvParser {
        final IntIntMap opMap;
        final ObjectMap<String, String> filemap;
        final SkinType skinType;
        int canvasW = 640;
        int canvasH = 480;
        final List<SimpleSource> sources = new ArrayList<>();
        final List<SimpleSprite> sprites = new ArrayList<>();
        final List<SimpleDest> destinations = new ArrayList<>();
        final Map<Integer, SimpleLane> laneMap = new TreeMap<>();
        final SimpleSprite[] judgeSprites = new SimpleSprite[6];
        final SimpleDest[] judgeDests = new SimpleDest[6];
        final SimpleSprite[] comboSprites = new SimpleSprite[6];
        final SimpleDest[] comboDests = new SimpleDest[6];
        boolean judgeShift = true;

        SimpleSprite lastSprite = null;
        SimpleDest lastDest = null;
        int spriteSeq = 0;
        final Set<String> visitedIncludes = new HashSet<>();

        Lr2CsvParser(IntIntMap opMap, ObjectMap<String, String> filemap, SkinHeader header) {
            this.opMap = opMap != null ? opMap : new IntIntMap();
            this.filemap = filemap != null ? filemap : new ObjectMap<>();
            this.skinType = header != null ? header.getSkinType() : SkinType.PLAY_7KEYS;
            if (header != null && header.getResolution() != null && header.getResolution().width > 0) {
                this.canvasW = header.getResolution().width;
                this.canvasH = header.getResolution().height;
            }
        }

        static int pInt(String[] parts, int idx, int defVal) {
            if (idx >= parts.length || parts[idx] == null) return defVal;
            String s = parts[idx].trim();
            int cmt = s.indexOf("//");
            if (cmt >= 0) s = s.substring(0, cmt).trim();
            if (s.isEmpty()) return defVal;
            try {
                return Integer.parseInt(s);
            } catch (NumberFormatException e) {
                try {
                    return (int) Math.round(Double.parseDouble(s));
                } catch (NumberFormatException e2) {
                    return defVal;
                }
            }
        }

        static String pStr(String[] parts, int idx) {
            if (idx >= parts.length || parts[idx] == null) return "";
            String s = parts[idx].trim();
            int cmt = s.indexOf("//");
            if (cmt >= 0) s = s.substring(0, cmt).trim();
            return s;
        }

        boolean evalIfOps(String[] parts) {
            boolean any = false;
            for (int i = 1; i < parts.length; i++) {
                String s = pStr(parts, i);
                if (s.isEmpty()) continue;
                int v;
                try {
                    v = Integer.parseInt(s);
                } catch (NumberFormatException e) {
                    continue;
                }
                if (v == 0) continue;
                any = true;
                if (v > 0) {
                    if (opMap.get(v, 0) != 1) return false;
                } else {
                    if (opMap.get(-v, 0) == 1) return false;
                }
            }
            return any || parts.length <= 1;
        }

        void parseFile(Path filePath) {
            if (filePath == null || !Files.isRegularFile(filePath)) return;
            String canon;
            try {
                canon = filePath.toAbsolutePath().normalize().toString().toLowerCase(Locale.ROOT);
            } catch (Throwable t) {
                canon = filePath.toString().toLowerCase(Locale.ROOT);
            }
            if (!visitedIncludes.add(canon)) return;

            Deque<boolean[]> ifStack = new ArrayDeque<>();
            Charset ms932;
            try {
                ms932 = Charset.forName("MS932");
            } catch (Throwable t) {
                ms932 = StandardCharsets.UTF_8;
            }

            try (BufferedReader br = new BufferedReader(new InputStreamReader(
                    Files.newInputStream(filePath),
                    ms932.newDecoder().onMalformedInput(CodingErrorAction.REPLACE).onUnmappableCharacter(CodingErrorAction.REPLACE)))) {
                String rawLine;
                while ((rawLine = br.readLine()) != null) {
                    String line = rawLine.trim();
                    if (line.isEmpty() || line.startsWith("//") || !line.startsWith("#")) continue;

                    String[] parts = line.split(",", -1);
                    String cmd = parts[0].trim().toUpperCase(Locale.ROOT);

                    // Control flow directives (#IF / #ELSEIF / #ELSE / #ENDIF)
                    if (cmd.equals("#IF")) {
                        boolean parentActive = ifStack.isEmpty() || ifStack.peek()[1];
                        boolean cond = parentActive && evalIfOps(parts);
                        ifStack.push(new boolean[] { parentActive, cond, cond });
                        continue;
                    } else if (cmd.equals("#ELSEIF")) {
                        if (!ifStack.isEmpty()) {
                            boolean[] top = ifStack.peek();
                            boolean cond = top[0] && !top[2] && evalIfOps(parts);
                            top[1] = cond;
                            if (cond) top[2] = true;
                        }
                        continue;
                    } else if (cmd.equals("#ELSE")) {
                        if (!ifStack.isEmpty()) {
                            boolean[] top = ifStack.peek();
                            top[1] = top[0] && !top[2];
                            if (top[1]) top[2] = true;
                        }
                        continue;
                    } else if (cmd.equals("#ENDIF")) {
                        if (!ifStack.isEmpty()) ifStack.pop();
                        continue;
                    }

                    boolean active = ifStack.isEmpty() || ifStack.peek()[1];
                    if (!active) continue;

                    if (cmd.equals("#RESOLUTION")) {
                        int res = pInt(parts, 1, 0);
                        if (res == 0) { canvasW = 640; canvasH = 480; }
                        else if (res == 1) { canvasW = 1280; canvasH = 720; }
                        else if (res == 2) { canvasW = 1920; canvasH = 1080; }
                    } else if (cmd.equals("#INCLUDE")) {
                        String incRaw = pStr(parts, 1);
                        if (!incRaw.isEmpty()) {
                            File incFile = resolveLr2WildcardFile(incRaw, filemap, "skin");
                            if (incFile != null && incFile.isFile()) {
                                parseFile(incFile.toPath());
                            }
                        }
                    } else if (cmd.equals("#IMAGE")) {
                        String imgRaw = pStr(parts, 1);
                        int idx = sources.size();
                        SimpleSource src = new SimpleSource();
                        src.id = String.valueOf(idx);
                        src.pattern = normalizeLr2Path(imgRaw);
                        File resolved = resolveLr2WildcardFile(imgRaw, filemap, "skin");
                        src.resolvedPath = resolved != null ? resolved.getAbsolutePath() : "";
                        sources.add(src);
                    } else if (cmd.equals("#SRC_IMAGE")) {
                        int gr = pInt(parts, 2, -1);
                        int x = pInt(parts, 3, 0);
                        int y = pInt(parts, 4, 0);
                        int w = pInt(parts, 5, 0);
                        int h = pInt(parts, 6, 0);
                        int divx = Math.max(1, pInt(parts, 7, 1));
                        int divy = Math.max(1, pInt(parts, 8, 1));
                        int cycle = pInt(parts, 9, 0);
                        int timer = pInt(parts, 10, 0);
                        if (gr >= 0 && !(w == 0 && h == 0)) {
                            SimpleSprite sp = new SimpleSprite();
                            sp.id = "lr2_img_" + (spriteSeq++);
                            sp.srcId = String.valueOf(gr);
                            sp.kind = "image";
                            sp.x = x;
                            sp.y = y;
                            sp.w = w;
                            sp.h = h;
                            sp.divx = divx;
                            sp.divy = divy;
                            sp.cycle = cycle;
                            sp.timerId = timer;
                            sprites.add(sp);
                            lastSprite = sp;
                            lastDest = null;
                        } else {
                            lastSprite = null;
                            lastDest = null;
                        }
                    } else if (cmd.equals("#DST_IMAGE")) {
                        if (lastSprite != null) {
                            addLr2DestKeyframe(lastSprite.id, parts, false, null, false, 0);
                        }
                    } else if (cmd.equals("#SRC_SLIDER")) {
                        int gr = pInt(parts, 2, -1);
                        int x = pInt(parts, 3, 0);
                        int y = pInt(parts, 4, 0);
                        int w = pInt(parts, 5, 0);
                        int h = pInt(parts, 6, 0);
                        int divx = Math.max(1, pInt(parts, 7, 1));
                        int divy = Math.max(1, pInt(parts, 8, 1));
                        int cycle = pInt(parts, 9, 0);
                        int timer = pInt(parts, 10, 0);
                        int type = pInt(parts, 13, 0);
                        if (gr >= 0 && !(w == 0 && h == 0)) {
                            SimpleSprite sp = new SimpleSprite();
                            sp.id = "lr2_slider_" + (spriteSeq++);
                            sp.srcId = String.valueOf(gr);
                            sp.kind = (type == 4) ? "hidden" : "slider";
                            sp.x = x;
                            sp.y = y;
                            sp.w = w;
                            sp.h = h;
                            sp.divx = divx;
                            sp.divy = divy;
                            sp.cycle = cycle;
                            sp.timerId = timer;
                            sprites.add(sp);
                            lastSprite = sp;
                            lastDest = null;
                        }
                    } else if (cmd.equals("#DST_SLIDER")) {
                        if (lastSprite != null) {
                            addLr2DestKeyframe(lastSprite.id, parts, false, null, false, 0);
                        }
                    } else if (cmd.equals("#SRC_NOTE") || cmd.equals("#SRC_LN_START") || cmd.equals("#SRC_LN_BODY")
                            || cmd.equals("#SRC_LN_END") || cmd.equals("#SRC_MINE")
                            || cmd.equals("#SRC_HCN_START") || cmd.equals("#SRC_HCN_BODY") || cmd.equals("#SRC_HCN_END")) {
                        int laneIdx = pInt(parts, 1, -1);
                        int gr = pInt(parts, 2, -1);
                        int x = pInt(parts, 3, 0);
                        int y = pInt(parts, 4, 0);
                        int w = pInt(parts, 5, 0);
                        int h = pInt(parts, 6, 0);
                        int divx = Math.max(1, pInt(parts, 7, 1));
                        int divy = Math.max(1, pInt(parts, 8, 1));
                        int cycle = pInt(parts, 9, 0);
                        int timer = pInt(parts, 10, 0);
                        if (laneIdx >= 0 && gr >= 0 && !(w == 0 && h == 0)) {
                            SimpleSprite sp = new SimpleSprite();
                            sp.id = "lr2_" + cmd.substring(5).toLowerCase(Locale.ROOT) + "_" + laneIdx + "_" + (spriteSeq++);
                            sp.srcId = String.valueOf(gr);
                            sp.kind = "image";
                            sp.x = x;
                            sp.y = y;
                            sp.w = w;
                            sp.h = h;
                            sp.divx = divx;
                            sp.divy = divy;
                            sp.cycle = cycle;
                            sp.timerId = timer;
                            sprites.add(sp);

                            SimpleLane lane = laneMap.computeIfAbsent(laneIdx, k -> {
                                SimpleLane nl = new SimpleLane();
                                nl.index = k;
                                return nl;
                            });
                            if (cmd.equals("#SRC_NOTE") && lane.noteId.isEmpty()) lane.noteId = sp.id;
                            else if ((cmd.equals("#SRC_LN_START") || cmd.equals("#SRC_HCN_START")) && lane.lnStartId.isEmpty()) lane.lnStartId = sp.id;
                            else if ((cmd.equals("#SRC_LN_BODY") || cmd.equals("#SRC_HCN_BODY")) && lane.lnBodyId.isEmpty()) lane.lnBodyId = sp.id;
                            else if ((cmd.equals("#SRC_LN_END") || cmd.equals("#SRC_HCN_END")) && lane.lnEndId.isEmpty()) lane.lnEndId = sp.id;
                            else if (cmd.equals("#SRC_MINE") && lane.mineId.isEmpty()) lane.mineId = sp.id;
                        }
                    } else if (cmd.equals("#DST_NOTE")) {
                        int laneIdx = pInt(parts, 1, -1);
                        int x = pInt(parts, 3, 0);
                        int y = pInt(parts, 4, 0);
                        int w = pInt(parts, 5, 0);
                        int h = pInt(parts, 6, 0);
                        if (laneIdx >= 0 && w > 0) {
                            SimpleLane lane = laneMap.computeIfAbsent(laneIdx, k -> {
                                SimpleLane nl = new SimpleLane();
                                nl.index = k;
                                return nl;
                            });
                            if (lane.w == 0) {
                                // LR2 Y-down: note bottom sits at (y + h), lane spans from screen top (0) to (y + h)
                                int laneBottomLr2 = y + h;
                                lane.x = x;
                                lane.y = canvasH - laneBottomLr2;
                                lane.w = w;
                                lane.h = Math.max(1, laneBottomLr2);
                                lane.noteH = Math.max(1, h);
                            }
                        }
                    } else if (cmd.equals("#SRC_NOWJUDGE_1P")) {
                        int lr2Idx = pInt(parts, 1, -1);
                        int gr = pInt(parts, 2, -1);
                        int x = pInt(parts, 3, 0);
                        int y = pInt(parts, 4, 0);
                        int w = pInt(parts, 5, 0);
                        int h = pInt(parts, 6, 0);
                        int divx = Math.max(1, pInt(parts, 7, 1));
                        int divy = Math.max(1, pInt(parts, 8, 1));
                        int cycle = pInt(parts, 9, 0);
                        int timer = pInt(parts, 10, 0);
                        int noshift = pInt(parts, 11, 0);
                        if (noshift == 1) judgeShift = false;
                        if (lr2Idx >= 0 && lr2Idx <= 5 && gr >= 0 && !(w == 0 && h == 0)) {
                            // Map LR2 index (5=PGREAT, 4=GREAT, 3=GOOD, 2=BAD, 1=POOR, 0=MISS) -> JsonSkin (0=PG..5=MISS)
                            int jsonIdx = 5 - lr2Idx;
                            SimpleSprite sp = new SimpleSprite();
                            sp.id = "lr2_judge_" + jsonIdx;
                            sp.srcId = String.valueOf(gr);
                            sp.kind = "image";
                            sp.x = x;
                            sp.y = y;
                            sp.w = w;
                            sp.h = h;
                            sp.divx = divx;
                            sp.divy = divy;
                            sp.cycle = cycle;
                            sp.timerId = timer;
                            sprites.add(sp);
                            judgeSprites[jsonIdx] = sp;
                        }
                    } else if (cmd.equals("#DST_NOWJUDGE_1P")) {
                        int lr2Idx = pInt(parts, 1, -1);
                        if (lr2Idx >= 0 && lr2Idx <= 5) {
                            int jsonIdx = 5 - lr2Idx;
                            SimpleSprite sp = judgeSprites[jsonIdx];
                            if (sp != null) {
                                SimpleDest jd = judgeDests[jsonIdx];
                                if (jd == null) {
                                    jd = new SimpleDest();
                                    jd.id = sp.id;
                                    jd.offsetIds.add(3);
                                    jd.offsetIds.add(32);
                                    judgeDests[jsonIdx] = jd;
                                }
                                addLr2DestKeyframe(sp.id, parts, true, jd, false, 0);
                            }
                        }
                    } else if (cmd.equals("#SRC_NOWCOMBO_1P")) {
                        int lr2Idx = pInt(parts, 1, -1);
                        int gr = pInt(parts, 2, -1);
                        int x = pInt(parts, 3, 0);
                        int y = pInt(parts, 4, 0);
                        int w = pInt(parts, 5, 0);
                        int h = pInt(parts, 6, 0);
                        int divx = Math.max(1, pInt(parts, 7, 10));
                        int divy = Math.max(1, pInt(parts, 8, 1));
                        int cycle = pInt(parts, 9, 0);
                        int timer = pInt(parts, 10, 0);
                        int align = pInt(parts, 12, 1);
                        int digit = pInt(parts, 13, 6);
                        int space = pInt(parts, 14, 0);
                        if (lr2Idx >= 0 && lr2Idx <= 5 && gr >= 0 && !(w == 0 && h == 0)) {
                            int jsonIdx = 5 - lr2Idx;
                            SimpleSprite sp = new SimpleSprite();
                            sp.id = "lr2_combo_" + jsonIdx;
                            sp.srcId = String.valueOf(gr);
                            sp.kind = "value";
                            sp.x = x;
                            sp.y = y;
                            sp.w = w;
                            sp.h = h;
                            sp.divx = divx;
                            sp.divy = divy;
                            sp.cycle = cycle;
                            sp.timerId = timer;
                            sp.digit = digit;
                            sp.align = align;
                            sp.space = space;
                            sprites.add(sp);
                            comboSprites[jsonIdx] = sp;
                        }
                    } else if (cmd.equals("#DST_NOWCOMBO_1P")) {
                        int lr2Idx = pInt(parts, 1, -1);
                        if (lr2Idx >= 0 && lr2Idx <= 5) {
                            int jsonIdx = 5 - lr2Idx;
                            SimpleSprite sp = comboSprites[jsonIdx];
                            if (sp != null) {
                                SimpleDest cd = comboDests[jsonIdx];
                                if (cd == null) {
                                    cd = new SimpleDest();
                                    cd.id = sp.id;
                                    cd.offsetIds.add(3);
                                    cd.offsetIds.add(32);
                                    comboDests[jsonIdx] = cd;
                                }
                                int refJudgeH = 0;
                                if (judgeDests[jsonIdx] != null && !judgeDests[jsonIdx].keyframes.isEmpty()) {
                                    refJudgeH = judgeDests[jsonIdx].keyframes.get(0).h;
                                }
                                addLr2DestKeyframe(sp.id, parts, true, cd, true, refJudgeH);
                            }
                        }
                    }
                }
            } catch (Throwable ignored) {}
        }

        void addLr2DestKeyframe(String id, String[] parts, boolean isJudge, SimpleDest existingDest, boolean relativeCombo, int refJudgeH) {
            int time = pInt(parts, 2, 0);
            int x = pInt(parts, 3, 0);
            int yLr2 = pInt(parts, 4, 0);
            int w = pInt(parts, 5, 0);
            int h = pInt(parts, 6, 0);
            int acc = pInt(parts, 7, 0);
            int a = pInt(parts, 8, 255);
            int r = pInt(parts, 9, 255);
            int g = pInt(parts, 10, 255);
            int b = pInt(parts, 11, 255);
            int blend = pInt(parts, 12, 0);
            int angle = pInt(parts, 14, 0);
            int loop = pInt(parts, 16, 0);
            int timer = pInt(parts, 17, 0);
            int offset = pInt(parts, 21, 0);

            SimpleKeyframe kf = new SimpleKeyframe();
            kf.time = time;
            kf.x = x;
            // For relative #DST_NOWCOMBO_1P, yLr2 is relative to judge top (0 = flush with judge); otherwise convert top-down to bottom-up
            kf.y = relativeCombo
                ? ((refJudgeH > 0 ? (refJudgeH - h) : 0) - yLr2)
                : (canvasH - yLr2 - h);
            kf.w = w;
            kf.h = h;
            kf.acc = acc;
            kf.a = a;
            kf.r = r;
            kf.g = g;
            kf.b = b;
            kf.angle = angle;

            if (isJudge && existingDest != null) {
                if (existingDest.keyframes.isEmpty()) {
                    existingDest.blend = blend;
                    existingDest.loopTime = loop;
                    existingDest.timerId = timer;
                    if (offset > 0 && !existingDest.offsetIds.contains(offset)) {
                        existingDest.offsetIds.add(offset);
                    }
                }
                existingDest.keyframes.add(kf);
                return;
            }

            if (lastDest == null || !lastDest.id.equals(id)) {
                lastDest = new SimpleDest();
                lastDest.id = id;
                lastDest.blend = blend;
                lastDest.loopTime = loop;
                lastDest.timerId = timer;
                if (offset > 0) lastDest.offsetIds.add(offset);
                destinations.add(lastDest);
            }
            lastDest.keyframes.add(kf);
        }

        List<SimpleJudge> buildJudges() {
            List<SimpleJudge> out = new ArrayList<>();
            boolean any = false;
            for (SimpleDest d : judgeDests) {
                if (d != null) { any = true; break; }
            }
            if (!any) return out;
            SimpleJudge j = new SimpleJudge();
            j.index = 0;
            j.shift = judgeShift;
            for (int i = 0; i < 6; i++) {
                if (judgeDests[i] != null) {
                    j.images.add(judgeDests[i]);
                } else if (judgeDests[0] != null) {
                    j.images.add(judgeDests[0]);
                }
                if (comboDests[i] != null) {
                    j.numbers.add(comboDests[i]);
                } else if (i <= 2 && comboDests[0] != null) {
                    j.numbers.add(comboDests[0]);
                }
            }
            out.add(j);
            return out;
        }
    }

    static String esc(String s) {
        if (s == null) return "";
        StringBuilder sb = new StringBuilder(s.length() + 8);
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '"': sb.append("\\\""); break;
                case '\\': sb.append("\\\\"); break;
                case '\n': sb.append("\\n"); break;
                case '\r': sb.append("\\r"); break;
                case '\t': sb.append("\\t"); break;
                default:
                    if (c < 0x20) sb.append(String.format("\\u%04x", (int) c));
                    else sb.append(c);
            }
        }
        return sb.toString();
    }

    static String jstr(String s) { return "\"" + esc(s) + "\""; }

    static int timerId(TimerProperty tp) {
        if (tp == null) return 0;
        try { return tp.getTimerId(); } catch (Throwable t) { return 0; }
    }

    static SkinHeader loadAnyHeader(Path p) {
        String lower = p.toString().toLowerCase(Locale.ROOT);
        try {
            if (lower.endsWith(".luaskin")) {
                return new LuaSkinLoader().loadHeader(p);
            } else if (lower.endsWith(".json")) {
                return new JSONSkinLoader().loadHeader(p);
            } else if (lower.endsWith(".lr2skin")) {
                Config cfg = new Config();
                return new LR2SkinHeaderLoader(cfg).loadSkin(p, null);
            }
        } catch (Throwable ignored) {}
        return null;
    }

    static String formatOf(String p) {
        String l = p.toLowerCase(Locale.ROOT);
        if (l.endsWith(".luaskin")) return "lua";
        if (l.endsWith(".json")) return "json";
        return "lr2";
    }

    static String headerToJson(String relPath, SkinHeader h) {
        int typeId = h.getSkinType() != null ? h.getSkinType().getId() : -1;
        String typeName = h.getSkinType() != null ? h.getSkinType().getName() : "Unknown";
        int rw = h.getResolution() != null ? h.getResolution().width : 1280;
        int rh = h.getResolution() != null ? h.getResolution().height : 720;
        if (h.getSourceResolution() != null && h.getSourceResolution().width > 0) {
            rw = h.getSourceResolution().width;
            rh = h.getSourceResolution().height;
        }
        return "{"
            + "\"path\":" + jstr(relPath.replace('\\', '/')) + ","
            + "\"name\":" + jstr(h.getName() != null ? h.getName() : relPath) + ","
            + "\"author\":" + jstr(h.getAuthor() != null ? h.getAuthor() : "") + ","
            + "\"skinTypeId\":" + typeId + ","
            + "\"skinTypeName\":" + jstr(typeName) + ","
            + "\"resolutionW\":" + rw + ","
            + "\"resolutionH\":" + rh + ","
            + "\"format\":" + jstr(formatOf(relPath))
            + "}";
    }

    static void runList(String pathsFile, String outFile) throws Exception {
        List<String> lines = Files.readAllLines(Paths.get(pathsFile), StandardCharsets.UTF_8);
        StringBuilder sb = new StringBuilder();
        sb.append("[");
        boolean first = true;
        for (String line : lines) {
            String rel = line.trim();
            if (rel.isEmpty()) continue;
            Path p = Paths.get(rel);
            if (!Files.isRegularFile(p)) continue;
            SkinHeader h = loadAnyHeader(p);
            if (h == null || h.getSkinType() == null) continue;
            if (!first) sb.append(",");
            first = false;
            sb.append(headerToJson(rel, h));
        }
        sb.append("]");
        Files.writeString(Paths.get(outFile), sb.toString(), StandardCharsets.UTF_8);
    }

    static String simpleDestToJson(SimpleDest d) {
        StringBuilder sb = new StringBuilder();
        sb.append("{");
        sb.append("\"id\":").append(jstr(d.id != null ? d.id : "")).append(",");
        sb.append("\"blend\":").append(d.blend).append(",");
        sb.append("\"loopTime\":").append(d.loopTime).append(",");
        sb.append("\"timerId\":").append(d.timerId).append(",");
        sb.append("\"offsetIds\":[");
        for (int i = 0; i < d.offsetIds.size(); i++) {
            if (i > 0) sb.append(",");
            sb.append(d.offsetIds.get(i));
        }
        sb.append("],\"keyframes\":[");
        for (int i = 0; i < d.keyframes.size(); i++) {
            SimpleKeyframe k = d.keyframes.get(i);
            if (i > 0) sb.append(",");
            sb.append("{")
              .append("\"time\":").append(k.time).append(",")
              .append("\"x\":").append(k.x).append(",")
              .append("\"y\":").append(k.y).append(",")
              .append("\"w\":").append(k.w).append(",")
              .append("\"h\":").append(k.h).append(",")
              .append("\"a\":").append(k.a).append(",")
              .append("\"r\":").append(k.r).append(",")
              .append("\"g\":").append(k.g).append(",")
              .append("\"b\":").append(k.b).append(",")
              .append("\"angle\":").append(k.angle).append(",")
              .append("\"acc\":").append(k.acc)
              .append("}");
        }
        sb.append("]}");
        return sb.toString();
    }

    static String destToJson(JsonSkin.Destination d) {
        StringBuilder sb = new StringBuilder();
        sb.append("{");
        sb.append("\"id\":").append(jstr(d.id != null ? d.id : "")).append(",");
        sb.append("\"blend\":").append(d.blend).append(",");
        sb.append("\"loopTime\":").append(d.loop).append(",");
        sb.append("\"timerId\":").append(timerId(d.timer)).append(",");
        sb.append("\"offsetIds\":[");
        List<Integer> offs = new ArrayList<>();
        if (d.offset > 0) offs.add(d.offset);
        if (d.offsets != null) {
            for (int oi : d.offsets) {
                if (oi > 0 && !offs.contains(oi)) offs.add(oi);
            }
        }
        for (int i = 0; i < offs.size(); i++) {
            if (i > 0) sb.append(",");
            sb.append(offs.get(i));
        }
        sb.append("],\"keyframes\":[");
        if (d.dst != null) {
            for (int i = 0; i < d.dst.length; i++) {
                JsonSkin.Animation a = d.dst[i];
                if (a == null) continue;
                if (i > 0) sb.append(",");
                sb.append("{")
                  .append("\"time\":").append(a.time).append(",")
                  .append("\"x\":").append(a.x).append(",")
                  .append("\"y\":").append(a.y).append(",")
                  .append("\"w\":").append(a.w).append(",")
                  .append("\"h\":").append(a.h).append(",")
                  .append("\"a\":").append(a.a).append(",")
                  .append("\"r\":").append(a.r).append(",")
                  .append("\"g\":").append(a.g).append(",")
                  .append("\"b\":").append(a.b).append(",")
                  .append("\"angle\":").append(a.angle).append(",")
                  .append("\"acc\":").append(a.acc)
                  .append("}");
            }
        }
        sb.append("]}");
        return sb.toString();
    }

    static String spriteToJson(String id, String src, String kind, int x, int y, int w, int h, int divx, int divy, int cycle, int tid) {
        return spriteToJson(id, src, kind, x, y, w, h, divx, divy, cycle, tid, 0, 0, 0);
    }

    static String spriteToJson(String id, String src, String kind, int x, int y, int w, int h, int divx, int divy, int cycle, int tid, int digit, int align, int space) {
        return "{"
            + "\"id\":" + jstr(id != null ? id : "") + ","
            + "\"srcId\":" + jstr(src != null ? src : "") + ","
            + "\"kind\":" + jstr(kind) + ","
            + "\"x\":" + x + ",\"y\":" + y + ",\"w\":" + w + ",\"h\":" + h + ","
            + "\"divx\":" + (divx > 0 ? divx : 1) + ",\"divy\":" + (divy > 0 ? divy : 1) + ","
            + "\"cycle\":" + cycle + ",\"timerId\":" + tid + ","
            + "\"digit\":" + digit + ",\"align\":" + align + ",\"space\":" + space
            + "}";
    }

    static SkinConfig.Property parsePropertyFile(String propFile) {
        SkinConfig.Property prop = new SkinConfig.Property();
        if (propFile == null || propFile.isEmpty() || propFile.equals("-")) return prop;
        try {
            Path pp = Paths.get(propFile);
            if (!Files.isRegularFile(pp)) return prop;
            String raw = Files.readString(pp, StandardCharsets.UTF_8);
            Json json = new Json();
            json.setIgnoreUnknownFields(true);
            SkinConfig.Property parsed = json.fromJson(SkinConfig.Property.class, raw);
            if (parsed != null) return parsed;
        } catch (Throwable ignored) {}
        return prop;
    }

    static void runInspect(String relPath, String propFile, String outFile) throws Exception {
        Path p = Paths.get(relPath);
        SkinConfig.Property prop = parsePropertyFile(propFile);
        SkinHeader header = null;
        JsonSkin.Skin sk = null;
        Lr2CsvParser lr2 = null;
        ObjectMap<String, String> filemap = new ObjectMap<>();

        String lower = relPath.toLowerCase(Locale.ROOT);
        if (lower.endsWith(".luaskin")) {
            HeadlessLuaLoader loader = new HeadlessLuaLoader();
            SkinHeader tmpH = loader.loadHeader(p);
            if (tmpH != null) {
                header = tmpH;
                try {
                    loader.load(p, tmpH.getSkinType(), prop);
                    if (loader.capturedHeader != null) header = loader.capturedHeader;
                    sk = loader.capturedSkin;
                    if (loader.capturedFilemap != null) filemap = loader.capturedFilemap;
                } catch (Throwable ignored) {}
            }
        } else if (lower.endsWith(".json")) {
            HeadlessJsonLoader loader = new HeadlessJsonLoader();
            SkinHeader tmpH = loader.loadHeader(p);
            if (tmpH != null) {
                header = tmpH;
                try {
                    loader.load(p, tmpH.getSkinType(), prop);
                    if (loader.capturedHeader != null) header = loader.capturedHeader;
                    sk = loader.capturedSkin;
                    if (loader.capturedFilemap != null) filemap = loader.capturedFilemap;
                } catch (Throwable ignored) {}
            }
        } else if (lower.endsWith(".lr2skin")) {
            Config cfg = new Config();
            LR2SkinHeaderLoader hloader = new LR2SkinHeaderLoader(cfg);
            header = hloader.loadSkin(p, null, prop);
            if (header != null && header.getCustomFiles() != null) {
                for (SkinHeader.CustomFile cf : header.getCustomFiles()) {
                    String sel = cf.getSelectedFilename();
                    if ((sel == null || sel.isEmpty()) && cf.def != null && !cf.def.isEmpty()) {
                        sel = cf.def;
                    }
                    // Also check explicit property overrides from caller
                    if (prop != null && prop.getFile() != null) {
                        for (SkinConfig.FilePath fp : prop.getFile()) {
                            if (fp != null && cf.name != null && cf.name.equals(fp.name) && fp.path != null && !fp.path.isEmpty()) {
                                sel = fp.path;
                                break;
                            }
                        }
                    }
                    if (sel != null && !sel.isEmpty()) {
                        filemap.put(cf.path, sel);
                        filemap.put(normalizeLr2Path(cf.path), sel);
                    }
                }
            }
            if (header != null) {
                lr2 = new Lr2CsvParser(hloader.getOption(), filemap, header);
                lr2.parseFile(p);
            }
        }

        if (header == null) {
            System.err.println("Failed to load skin header: " + relPath);
            System.exit(2);
            return;
        }

        int canvasW;
        int canvasH;
        if (sk != null && sk.w > 0) {
            canvasW = sk.w;
            canvasH = sk.h;
        } else if (lr2 != null && lr2.canvasW > 0) {
            canvasW = lr2.canvasW;
            canvasH = lr2.canvasH;
        } else if (header.getSourceResolution() != null && header.getSourceResolution().width > 0) {
            canvasW = header.getSourceResolution().width;
            canvasH = header.getSourceResolution().height;
        } else if (header.getResolution() != null && header.getResolution().width > 0) {
            canvasW = header.getResolution().width;
            canvasH = header.getResolution().height;
        } else {
            canvasW = 1280;
            canvasH = 720;
        }

        StringBuilder sb = new StringBuilder(32768);
        sb.append("{");
        sb.append("\"header\":").append(headerToJson(relPath, header)).append(",");
        sb.append("\"canvasW\":").append(canvasW).append(",");
        sb.append("\"canvasH\":").append(canvasH).append(",");

        // Options
        sb.append("\"options\":[");
        SkinHeader.CustomOption[] opts = header.getCustomOptions();
        if (opts != null) {
            for (int i = 0; i < opts.length; i++) {
                SkinHeader.CustomOption o = opts[i];
                if (i > 0) sb.append(",");
                sb.append("{\"name\":").append(jstr(o.name)).append(",\"contents\":[");
                if (o.contents != null) {
                    for (int j = 0; j < o.contents.length; j++) {
                        if (j > 0) sb.append(",");
                        sb.append(jstr(o.contents[j]));
                    }
                }
                sb.append("],\"optionIds\":[");
                if (o.option != null) {
                    for (int j = 0; j < o.option.length; j++) {
                        if (j > 0) sb.append(",");
                        sb.append(o.option[j]);
                    }
                }
                sb.append("],\"defaultOption\":").append(o.getDefaultOption()).append("}");
            }
        }
        sb.append("],");

        // Files
        sb.append("\"files\":[");
        SkinHeader.CustomFile[] files = header.getCustomFiles();
        if (files != null) {
            for (int i = 0; i < files.length; i++) {
                SkinHeader.CustomFile f = files[i];
                if (i > 0) sb.append(",");
                sb.append("{")
                  .append("\"name\":").append(jstr(f.name)).append(",")
                  .append("\"pattern\":").append(jstr(f.path)).append(",")
                  .append("\"defaultName\":").append(jstr(f.def != null ? f.def : "")).append(",")
                  .append("\"choices\":[]")
                  .append("}");
            }
        }
        sb.append("],");

        // Offsets
        sb.append("\"offsets\":[");
        SkinHeader.CustomOffset[] offsets = header.getCustomOffsets();
        if (offsets != null) {
            for (int i = 0; i < offsets.length; i++) {
                SkinHeader.CustomOffset of = offsets[i];
                if (i > 0) sb.append(",");
                sb.append("{")
                  .append("\"name\":").append(jstr(of.name)).append(",")
                  .append("\"id\":").append(of.id).append(",")
                  .append("\"x\":").append(of.x).append(",")
                  .append("\"y\":").append(of.y).append(",")
                  .append("\"w\":").append(of.w).append(",")
                  .append("\"h\":").append(of.h).append(",")
                  .append("\"r\":").append(of.r).append(",")
                  .append("\"a\":").append(of.a)
                  .append("}");
            }
        }
        sb.append("],");

        // Categories
        sb.append("\"categories\":[");
        SkinHeader.CustomCategory[] cats = header.getCustomCategories();
        if (cats != null) {
            for (int i = 0; i < cats.length; i++) {
                SkinHeader.CustomCategory cat = cats[i];
                if (i > 0) sb.append(",");
                sb.append("{\"name\":").append(jstr(cat.name)).append(",\"items\":[");
                if (cat.items != null) {
                    for (int j = 0; j < cat.items.length; j++) {
                        if (j > 0) sb.append(",");
                        sb.append(jstr(cat.items[j].name));
                    }
                }
                sb.append("]}");
            }
        }
        sb.append("],");

        // Sources
        sb.append("\"sources\":[");
        if (sk != null && sk.source != null) {
            Path skinParent = p.getParent();
            boolean first = true;
            for (JsonSkin.Source src : sk.source) {
                if (src == null || src.id == null) continue;
                String resolved = "";
                try {
                    String rawSrc = src.path != null ? src.path : "";
                    File rf = SkinLoader.getPath(rawSrc, filemap);
                    if ((rf == null || !rf.exists()) && skinParent != null && !rawSrc.isEmpty()) {
                        String joined = skinParent.resolve(rawSrc).toString();
                        File rf2 = SkinLoader.getPath(joined, filemap);
                        if (rf2 != null && rf2.exists()) rf = rf2;
                    }
                    if (rf == null || !rf.exists()) {
                        rf = resolveLr2WildcardFile(rawSrc, filemap, skinParent != null ? skinParent.toString() : "skin");
                    }
                    if (rf != null && rf.exists()) resolved = rf.getAbsolutePath();
                } catch (Throwable ignored) {}
                if (!first) sb.append(",");
                first = false;
                sb.append("{")
                  .append("\"id\":").append(jstr(src.id)).append(",")
                  .append("\"pattern\":").append(jstr(src.path != null ? src.path : "")).append(",")
                  .append("\"resolvedPath\":").append(jstr(resolved))
                  .append("}");
            }
        } else if (lr2 != null) {
            for (int i = 0; i < lr2.sources.size(); i++) {
                SimpleSource src = lr2.sources.get(i);
                if (i > 0) sb.append(",");
                sb.append("{")
                  .append("\"id\":").append(jstr(src.id)).append(",")
                  .append("\"pattern\":").append(jstr(src.pattern)).append(",")
                  .append("\"resolvedPath\":").append(jstr(src.resolvedPath))
                  .append("}");
            }
        }
        sb.append("],");

        // Sprites
        sb.append("\"sprites\":[");
        {
            boolean first = true;
            if (sk != null) {
                if (sk.image != null) {
                    for (JsonSkin.Image img : sk.image) {
                        if (img == null || img.id == null) continue;
                        if (!first) sb.append(",");
                        first = false;
                        sb.append(spriteToJson(img.id, img.src, "image", img.x, img.y, img.w, img.h, img.divx, img.divy, img.cycle, timerId(img.timer)));
                    }
                }
                if (sk.slider != null) {
                    for (JsonSkin.Slider sl : sk.slider) {
                        if (sl == null || sl.id == null) continue;
                        if (!first) sb.append(",");
                        first = false;
                        sb.append(spriteToJson(sl.id, sl.src, "slider", sl.x, sl.y, sl.w, sl.h, sl.divx, sl.divy, sl.cycle, timerId(sl.timer)));
                    }
                }
                if (sk.hiddenCover != null) {
                    for (JsonSkin.HiddenCover hc : sk.hiddenCover) {
                        if (hc == null || hc.id == null) continue;
                        if (!first) sb.append(",");
                        first = false;
                        sb.append(spriteToJson(hc.id, hc.src, "hidden", hc.x, hc.y, hc.w, hc.h, hc.divx, hc.divy, hc.cycle, timerId(hc.timer)));
                    }
                }
                if (sk.liftCover != null) {
                    for (JsonSkin.LiftCover lc : sk.liftCover) {
                        if (lc == null || lc.id == null) continue;
                        if (!first) sb.append(",");
                        first = false;
                        sb.append(spriteToJson(lc.id, lc.src, "lift", lc.x, lc.y, lc.w, lc.h, lc.divx, lc.divy, lc.cycle, timerId(lc.timer)));
                    }
                }
                if (sk.value != null) {
                    for (JsonSkin.Value vl : sk.value) {
                        if (vl == null || vl.id == null) continue;
                        if (!first) sb.append(",");
                        first = false;
                        sb.append(spriteToJson(vl.id, vl.src, "value", vl.x, vl.y, vl.w, vl.h, vl.divx, vl.divy, vl.cycle, timerId(vl.timer), vl.digit, vl.align, vl.space));
                    }
                }
            } else if (lr2 != null) {
                for (SimpleSprite sp : lr2.sprites) {
                    if (!first) sb.append(",");
                    first = false;
                    sb.append(spriteToJson(sp.id, sp.srcId, sp.kind, sp.x, sp.y, sp.w, sp.h, sp.divx, sp.divy, sp.cycle, sp.timerId, sp.digit, sp.align, sp.space));
                }
            }
        }
        sb.append("],");

        // Destinations + note offset IDs
        List<Integer> noteOffsetIds = new ArrayList<>();
        sb.append("\"destinations\":[");
        if (sk != null && sk.destination != null) {
            boolean first = true;
            for (JsonSkin.Destination d : sk.destination) {
                if (d == null || d.id == null) continue;
                if (sk.note != null && sk.note.id != null && sk.note.id.equals(d.id)) {
                    if (d.offset > 0 && !noteOffsetIds.contains(d.offset)) noteOffsetIds.add(d.offset);
                    if (d.offsets != null) {
                        for (int oi : d.offsets) {
                            if (oi > 0 && !noteOffsetIds.contains(oi)) noteOffsetIds.add(oi);
                        }
                    }
                }
                if (!first) sb.append(",");
                first = false;
                sb.append(destToJson(d));
            }
        } else if (lr2 != null) {
            noteOffsetIds.add(30); // LR2 PlaySkin binds OFFSET_NOTES_1P (#30) by default
            for (int i = 0; i < lr2.destinations.size(); i++) {
                if (i > 0) sb.append(",");
                sb.append(simpleDestToJson(lr2.destinations.get(i)));
            }
        }
        sb.append("],");

        // Lanes
        sb.append("\"lanes\":[");
        if (sk != null && sk.note != null && sk.note.dst != null) {
            for (int i = 0; i < sk.note.dst.length; i++) {
                JsonSkin.Animation a = sk.note.dst[i];
                if (i > 0) sb.append(",");
                String nid = (sk.note.note != null && i < sk.note.note.length && sk.note.note[i] != null) ? sk.note.note[i] : "";
                String lns = (sk.note.lnstart != null && i < sk.note.lnstart.length && sk.note.lnstart[i] != null) ? sk.note.lnstart[i] : "";
                String lnb = (sk.note.lnbody != null && i < sk.note.lnbody.length && sk.note.lnbody[i] != null) ? sk.note.lnbody[i] : "";
                String lne = (sk.note.lnend != null && i < sk.note.lnend.length && sk.note.lnend[i] != null) ? sk.note.lnend[i] : "";
                String mne = (sk.note.mine != null && i < sk.note.mine.length && sk.note.mine[i] != null) ? sk.note.mine[i] : "";
                int nh = (sk.note.size != null && i < sk.note.size.length && sk.note.size[i] > 0) ? Math.round(sk.note.size[i]) : 0;
                sb.append("{")
                  .append("\"index\":").append(i).append(",")
                  .append("\"x\":").append(a != null ? a.x : 0).append(",")
                  .append("\"y\":").append(a != null ? a.y : 0).append(",")
                  .append("\"w\":").append(a != null ? a.w : 0).append(",")
                  .append("\"h\":").append(a != null ? a.h : 0).append(",")
                  .append("\"noteH\":").append(nh).append(",")
                  .append("\"noteId\":").append(jstr(nid)).append(",")
                  .append("\"lnStartId\":").append(jstr(lns)).append(",")
                  .append("\"lnBodyId\":").append(jstr(lnb)).append(",")
                  .append("\"lnEndId\":").append(jstr(lne)).append(",")
                  .append("\"mineId\":").append(jstr(mne))
                  .append("}");
            }
        } else if (lr2 != null) {
            boolean first = true;
            for (SimpleLane lane : lr2.laneMap.values()) {
                if (lane.w <= 0) continue;
                if (!first) sb.append(",");
                first = false;
                sb.append("{")
                  .append("\"index\":").append(lane.index).append(",")
                  .append("\"x\":").append(lane.x).append(",")
                  .append("\"y\":").append(lane.y).append(",")
                  .append("\"w\":").append(lane.w).append(",")
                  .append("\"h\":").append(lane.h).append(",")
                  .append("\"noteH\":").append(lane.noteH).append(",")
                  .append("\"noteId\":").append(jstr(lane.noteId)).append(",")
                  .append("\"lnStartId\":").append(jstr(lane.lnStartId)).append(",")
                  .append("\"lnBodyId\":").append(jstr(lane.lnBodyId)).append(",")
                  .append("\"lnEndId\":").append(jstr(lane.lnEndId)).append(",")
                  .append("\"mineId\":").append(jstr(lane.mineId))
                  .append("}");
            }
        }
        sb.append("],");

        sb.append("\"noteOffsetIds\":[");
        for (int i = 0; i < noteOffsetIds.size(); i++) {
            if (i > 0) sb.append(",");
            sb.append(noteOffsetIds.get(i));
        }
        sb.append("],");

        // Judges
        sb.append("\"judges\":[");
        if (sk != null && sk.judge != null) {
            boolean first = true;
            for (JsonSkin.Judge jd : sk.judge) {
                if (jd == null) continue;
                if (!first) sb.append(",");
                first = false;
                sb.append("{\"index\":").append(jd.index).append(",\"shift\":").append(jd.shift).append(",\"images\":[");
                if (jd.images != null) {
                    boolean f2 = true;
                    for (JsonSkin.Destination d : jd.images) {
                        if (d == null) continue;
                        if (!f2) sb.append(",");
                        f2 = false;
                        sb.append(destToJson(d));
                    }
                }
                sb.append("],\"numbers\":[");
                if (jd.numbers != null) {
                    boolean f3 = true;
                    for (JsonSkin.Destination d : jd.numbers) {
                        if (d == null) continue;
                        if (!f3) sb.append(",");
                        f3 = false;
                        sb.append(destToJson(d));
                    }
                }
                sb.append("]}");
            }
        } else if (lr2 != null) {
            List<SimpleJudge> ljudges = lr2.buildJudges();
            for (int i = 0; i < ljudges.size(); i++) {
                SimpleJudge jd = ljudges.get(i);
                if (i > 0) sb.append(",");
                sb.append("{\"index\":").append(jd.index).append(",\"shift\":").append(jd.shift).append(",\"images\":[");
                for (int j = 0; j < jd.images.size(); j++) {
                    if (j > 0) sb.append(",");
                    sb.append(simpleDestToJson(jd.images.get(j)));
                }
                sb.append("],\"numbers\":[");
                for (int j = 0; j < jd.numbers.size(); j++) {
                    if (j > 0) sb.append(",");
                    sb.append(simpleDestToJson(jd.numbers.get(j)));
                }
                sb.append("]}");
            }
        }
        sb.append("]}");

        Files.writeString(Paths.get(outFile), sb.toString(), StandardCharsets.UTF_8);
    }

    public static void main(String[] args) throws Exception {
        if (args.length < 3) {
            System.err.println("Usage: SkinInspector <list|inspect> ... <outFile>");
            System.exit(1);
        }
        if ("list".equals(args[0])) {
            runList(args[1], args[2]);
        } else if ("inspect".equals(args[0])) {
            runInspect(args[1], args[2], args[3]);
        }
    }
}
