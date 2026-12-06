package com.lodestonelauncher.agent;

import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;

import java.lang.instrument.ClassFileTransformer;
import java.security.ProtectionDomain;
import java.util.List;
import java.util.Map;

/**
 * Puts each watched method's hook call at the start of its body. Nothing else in the class changes: no branch is
 * added and the stack is empty again after the call, so the class's stack map frames stay valid and only the maximum
 * stack size is computed again.
 */
final class Transformer implements ClassFileTransformer {
    private final Map<String, List<Targets.Target>> targets;

    Transformer(Map<String, List<Targets.Target>> targets) {
        this.targets = targets;
    }

    boolean watches(String internalName) {
        return targets.containsKey(internalName);
    }

    @Override
    public byte[] transform(ClassLoader loader, String className, Class<?> redefined, ProtectionDomain domain,
                            byte[] bytes) {
        if (className == null) {
            return null;
        }
        List<Targets.Target> watched = targets.get(className);
        if (watched == null) {
            return null;
        }
        try {
            return rewrite(bytes, watched);
        } catch (Throwable failure) {
            // A class this ASM cannot read, such as one from a newer Java, stays as it was.
            Recorder.status("skipped", className + ": " + failure);
            return null;
        }
    }

    static byte[] rewrite(byte[] bytes, final List<Targets.Target> watched) {
        ClassReader reader = new ClassReader(bytes);
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        final boolean[] changed = {false};
        reader.accept(new ClassVisitor(Opcodes.ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(final int access, String name, final String descriptor, String signature,
                                             String[] exceptions) {
                MethodVisitor visitor = super.visitMethod(access, name, descriptor, signature, exceptions);
                if ((access & (Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE)) != 0) {
                    return visitor;
                }
                for (final Targets.Target target : watched) {
                    if (target.matches(name, descriptor)) {
                        changed[0] = true;
                        return new MethodVisitor(Opcodes.ASM9, visitor) {
                            @Override
                            public void visitCode() {
                                super.visitCode();
                                target.advice.emit(this, (access & Opcodes.ACC_STATIC) != 0,
                                        Type.getArgumentTypes(descriptor));
                            }
                        };
                    }
                }
                return visitor;
            }
        }, 0);
        return changed[0] ? writer.toByteArray() : null;
    }
}
