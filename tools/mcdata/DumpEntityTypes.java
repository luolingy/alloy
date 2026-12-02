import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.SharedConstants;

public class DumpEntityTypes {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        int i = 0;
        for (var t : BuiltInRegistries.ENTITY_TYPE) {
            System.out.println(i + "\t" + BuiltInRegistries.ENTITY_TYPE.getKey(t));
            i++;
        }
        System.err.println("TOTAL=" + i);
    }
}
