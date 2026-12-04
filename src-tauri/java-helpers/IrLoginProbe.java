import bms.player.beatoraja.ir.IRAccount;
import bms.player.beatoraja.ir.IRConnection;
import bms.player.beatoraja.ir.IRConnectionManager;
import bms.player.beatoraja.ir.IRPlayerData;
import bms.player.beatoraja.ir.IRResponse;
import java.lang.reflect.Constructor;

public class IrLoginProbe {
    public static void main(String[] args) {
        String irName = System.getenv("RAJA_IR_NAME");
        String irClass = System.getenv("RAJA_IR_CLASS");
        String userId = System.getenv("RAJA_IR_USER");
        String password = System.getenv("RAJA_IR_PASS");
        String playerName = System.getenv("RAJA_IR_PLAYER");
        if (irName == null) irName = "";
        if (userId == null) userId = "";
        if (password == null) password = "";
        if (playerName == null) playerName = "";

        try {
            IRConnection conn = null;
            if (irClass != null && !irClass.isEmpty()) {
                Class<?> cls = Class.forName(irClass);
                Constructor<?> ctor = cls.getDeclaredConstructor();
                ctor.setAccessible(true);
                conn = (IRConnection) ctor.newInstance();
            } else {
                conn = IRConnectionManager.getIRConnection(irName);
            }
            if (conn == null) {
                System.out.println("RAJA_RESULT|false||IR plugin class not found for: " + irName);
                return;
            }
            IRAccount account = new IRAccount(userId, password, playerName);
            IRResponse<IRPlayerData> resp = conn.login(account);
            if (resp == null) {
                System.out.println("RAJA_RESULT|false||IR plugin returned null response");
                return;
            }
            boolean ok = resp.isSucceeded();
            String msg = resp.getMessage() != null ? resp.getMessage().replace("\r", " ").replace("\n", " ") : "";
            String pname = "";
            if (resp.getData() != null && resp.getData().name != null) {
                pname = resp.getData().name.replace("|", " ").replace("\r", " ").replace("\n", " ");
            }
            System.out.println("RAJA_RESULT|" + ok + "|" + pname + "|" + msg);
        } catch (Throwable t) {
            String err = t.getClass().getSimpleName() + ": " + (t.getMessage() != null ? t.getMessage() : "");
            System.out.println("RAJA_RESULT|false||" + err.replace("\r", " ").replace("\n", " "));
        }
    }
}
