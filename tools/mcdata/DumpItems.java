import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.SharedConstants;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.level.block.Block;

/**
 * 导出物品注册表，以及「物品 → 方块默认状态」的映射。
 *
 * 输出三列：{@code itemId \t itemName \t blockStateId}。
 * 第三列只在物品是 BlockItem 时非空 —— 服务端处理 use_item_on 时，
 * 拿手持物品的 id 查这张表就知道该放哪个方块状态。
 */
public class DumpItems {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        int i = 0;
        int blockItems = 0;
        for (Item item : BuiltInRegistries.ITEM) {
            String name = BuiltInRegistries.ITEM.getKey(item).toString();
            String state = "-";
            if (item instanceof BlockItem bi) {
                Block b = bi.getBlock();
                state = Integer.toString(Block.getId(b.defaultBlockState()));
                blockItems++;
            }
            System.out.println(i + "\t" + name + "\t" + state);
            i++;
        }
        System.err.println("TOTAL=" + i + " BLOCK_ITEMS=" + blockItems);
    }
}
