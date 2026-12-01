import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.SharedConstants;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;

public class DumpBlocks {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        int i = 0;
        for (Block b : BuiltInRegistries.BLOCK) {
            var key = BuiltInRegistries.BLOCK.getKey(b);
            for (BlockState s : b.getStateDefinition().getPossibleStates()) {
                System.out.println(i + "\t" + key + "\t" + s);
                i++;
            }
        }
        System.err.println("TOTAL=" + i);
    }
}
