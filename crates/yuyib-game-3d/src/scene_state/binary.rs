use super::{
    BTreeMap, CollisionFlags3d, Error, Limit, LocalMatrixTransform3d, ModelState, ObjectState,
    Pose, RenderFlags3d, SceneState3d, Transform3d, ViewMask,
};

const MAGIC: [u8; 4] = *b"Y3DS";
pub(super) const HEADER_BYTES: usize = 4 + 2 + 16 + 4;
const MODEL: u8 = 1;
const VISIBLE: u8 = 2;
const OVERLAY: u8 = 4;
const RENDER: u8 = 8;
const DRAW: u8 = 16;
const COLLISION: u8 = 32;
const ENABLED: u8 = 64;
const MASK: u8 = 128;

pub(super) fn record_bytes(
    pose: Pose,
    model: bool,
    mask: bool,
    collision: Option<&CollisionFlags3d>,
) -> Result<usize, Error> {
    let pose_bytes = if matches!(pose, Pose::Matrix(_)) {
        64
    } else {
        40
    };
    let mut size = 16 + 16 + 2 + pose_bytes + usize::from(model) * 4 + usize::from(mask) * 8;
    if let Some(flags) = collision {
        Limit::CollisionTags.check(flags.collide_with.len())?;
        size += 1;
        for tag in std::iter::once(&flags.layer).chain(&flags.collide_with) {
            Limit::TagBytes.check(tag.len())?;
            size += 1 + tag.len();
        }
    }
    Ok(size)
}

impl SceneState3d {
    /// Версия формата Y3DS.
    pub const VERSION: u16 = 1;

    /// Кодирует снимок в порядке GUID без обращения к файловой системе.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.encoded_len);
        bytes.extend(MAGIC);
        bytes.extend(Self::VERSION.to_le_bytes());
        bytes.extend(self.scene.to_be_bytes());
        bytes.extend((self.objects.len() as u32).to_le_bytes());
        for (&id, object) in &self.objects {
            bytes.extend(id.to_be_bytes());
            bytes.extend(object.parent.unwrap_or_default().to_be_bytes());
            bytes.push(match object.pose {
                Pose::Standalone(_) => 0,
                Pose::Local(_) => 1,
                Pose::Matrix(_) => 2,
            });
            bytes.push(object.flags());
            match object.pose.local() {
                super::HierarchyLocalTransform::Matrix(matrix) => {
                    bytes.extend(matrix.column_major().into_iter().flat_map(f32::to_le_bytes))
                }
                super::HierarchyLocalTransform::Trs(local) => {
                    bytes.extend(
                        local
                            .translation
                            .into_iter()
                            .chain(local.rotation)
                            .chain(local.scale)
                            .flat_map(f32::to_le_bytes),
                    );
                }
            }
            if let Some(model) = object.model {
                bytes.extend(model.order.to_le_bytes());
            }
            if let Some(mask) = object.mask {
                bytes.extend(mask.bits().to_le_bytes());
            }
            if let Some(collision) = &object.collision {
                bytes.push(collision.collide_with.len() as u8);
                for tag in std::iter::once(&collision.layer).chain(&collision.collide_with) {
                    bytes.push(tag.len() as u8);
                    bytes.extend_from_slice(tag.as_bytes());
                }
            }
        }
        debug_assert_eq!(bytes.len(), self.encoded_len);
        bytes
    }

    /// Проверяет весь снимок, включая связи, композицию матриц и конец входа.
    ///
    /// # Errors
    /// Возвращает [`super::SceneStateError3d`] при неизвестной версии, превышении
    /// бюджета, повторе GUID, неверном поле или недопустимой иерархии.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, super::SceneStateError3d> {
        Limit::Bytes.check(bytes.len())?;
        let mut input = Reader { bytes, offset: 0 };
        if input.array()? != MAGIC {
            return Err(Error::InvalidMagic);
        }
        let version = u16::from_le_bytes(input.array()?);
        if version != Self::VERSION {
            return Err(Error::UnsupportedVersion(version));
        }
        let scene = input.guid()?;
        let count = u32::from_le_bytes(input.array()?) as usize;
        Limit::Objects.check(count)?;
        let mut objects = BTreeMap::new();
        for _ in 0..count {
            let id = input.guid()?;
            if objects.contains_key(&id) {
                return Err(Error::DuplicateId(id));
            }
            objects.insert(id, input.object(id)?);
        }
        if input.offset != bytes.len() {
            return Err(Error::TrailingBytes(bytes.len() - input.offset));
        }
        Self::checked(scene, objects, bytes.len())
    }
}

impl ObjectState {
    fn flags(&self) -> u8 {
        let mut bits = 0;
        if let Some(model) = self.model {
            bits |=
                MODEL | (u8::from(model.visible) * VISIBLE) | (u8::from(model.overlay) * OVERLAY);
        }
        if let Some(render) = self.render {
            bits |= RENDER | (u8::from(render.draw) * DRAW);
        }
        if let Some(collision) = &self.collision {
            bits |= COLLISION | (u8::from(collision.enabled) * ENABLED);
        }
        if self.mask.is_some() {
            bits |= MASK;
        }
        bits
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl Reader<'_> {
    fn take(&mut self, len: usize) -> Result<&[u8], Error> {
        let start = self.offset;
        let field = self
            .bytes
            .get(start..start + len)
            .ok_or(Error::Truncated(start))?;
        self.offset += len;
        Ok(field)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut bytes = [0; N];
        bytes.copy_from_slice(self.take(N)?);
        Ok(bytes)
    }

    fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.array::<1>()?[0])
    }

    fn guid(&mut self) -> Result<u128, Error> {
        let guid = u128::from_be_bytes(self.array()?);
        if guid == 0 {
            return Err(Error::ZeroGuid);
        }
        Ok(guid)
    }

    fn floats<const N: usize>(&mut self) -> Result<[f32; N], Error> {
        let mut values = [0.0; N];
        for value in &mut values {
            *value = f32::from_le_bytes(self.array()?);
        }
        Ok(values)
    }

    fn tag(&mut self, id: u128) -> Result<String, Error> {
        let len = usize::from(self.byte()?);
        Limit::TagBytes.check(len)?;
        std::str::from_utf8(self.take(len)?)
            .map(str::to_owned)
            .map_err(|_| Error::InvalidTag(id))
    }

    fn object(&mut self, id: u128) -> Result<ObjectState, Error> {
        let parent = u128::from_be_bytes(self.array()?);
        let kind = self.byte()?;
        let flags = self.byte()?;
        let has = |mask| flags & mask != 0;
        if (!has(MODEL) && has(VISIBLE | OVERLAY))
            || (!has(RENDER) && has(DRAW))
            || (!has(COLLISION) && has(ENABLED))
        {
            return Err(Error::InvalidRecord(id));
        }
        let pose = match kind {
            0 | 1 => {
                let value = Transform3d {
                    translation: self.floats()?,
                    rotation: self.floats()?,
                    scale: self.floats()?,
                };
                if kind == 0 {
                    Pose::Standalone(value)
                } else {
                    Pose::Local(value.into())
                }
            }
            2 => Pose::Matrix(LocalMatrixTransform3d::new(self.floats()?)),
            _ => return Err(Error::InvalidRecord(id)),
        };
        let model = if has(MODEL) {
            Some(ModelState {
                visible: has(VISIBLE),
                overlay: has(OVERLAY),
                order: i32::from_le_bytes(self.array()?),
            })
        } else {
            None
        };
        let mask = if has(MASK) {
            Some(ViewMask::from_bits(u64::from_le_bytes(self.array()?)))
        } else {
            None
        };
        let collision = if has(COLLISION) {
            let count = usize::from(self.byte()?);
            Limit::CollisionTags.check(count)?;
            let layer = self.tag(id)?;
            let mut collide_with = Vec::with_capacity(count);
            for _ in 0..count {
                collide_with.push(self.tag(id)?);
            }
            Some(CollisionFlags3d {
                enabled: has(ENABLED),
                layer,
                collide_with,
            })
        } else {
            None
        };
        Ok(ObjectState {
            parent: (parent != 0).then_some(parent),
            pose,
            model,
            mask,
            collision,
            render: has(RENDER).then(|| RenderFlags3d::new(has(DRAW))),
        })
    }
}
